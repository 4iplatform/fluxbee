use std::path::PathBuf;
use std::time::Duration;

use base64::Engine as _;
use fluxbee_sdk::blob::{BlobConfig, BlobRef, BlobToolkit};
use fluxbee_sdk::payload::TextV1Payload;
use mail_parser::{Address, MessageParser, MimeHeaders};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::errors::{AiSdkError, ProviderError, Result};
use crate::office_text::{cut_text, office_text, OfficeRead};

pub fn extract_text(payload: &Value) -> Option<String> {
    let parsed = TextV1Payload::from_value(payload).ok()?;
    parsed.content
}

pub fn build_text_response(content: impl Into<String>) -> Result<Value> {
    build_text_response_with_options(content, vec![], &TextResponseOptions::default())
}

const DEFAULT_MAX_ATTACHMENTS: usize = 8;
const DEFAULT_MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
const DEFAULT_MAX_ATTACHMENT_TEXT_CHARS: usize = 100_000;
/// The largest image a provider takes: Anthropic's 10 MB, which it counts on the base64 text, four
/// bytes for each three of the image.
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024 / 4 * 3;
/// An attached mail's type.
const MAIL_MIME: &str = "message/rfc822";

#[derive(Debug, Clone)]
pub struct ModelInputOptions {
    pub multimodal: bool,
    pub max_attachments: usize,
    pub max_attachment_bytes: u64,
    pub max_attachment_text_chars: usize,
    /// How long the message's blobs not yet in the hive's are waited for, all of them at once
    /// (`wait_for_files`): a message from another hive comes before them, as Syncthing brings them
    /// in 11 to 14 s (docs/digital-executive-v1-files.md §6, FINDINGS A-338). None looks for each
    /// once.
    pub blob_wait: Option<Duration>,
    pub blob_root: Option<PathBuf>,
}

impl Default for ModelInputOptions {
    fn default() -> Self {
        Self {
            multimodal: false,
            max_attachments: DEFAULT_MAX_ATTACHMENTS,
            max_attachment_bytes: DEFAULT_MAX_ATTACHMENT_BYTES,
            max_attachment_text_chars: DEFAULT_MAX_ATTACHMENT_TEXT_CHARS,
            blob_wait: None,
            blob_root: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TextResponseOptions {
    pub blob_root: Option<PathBuf>,
    pub max_message_bytes: usize,
    pub message_overhead_bytes: usize,
}

impl Default for TextResponseOptions {
    fn default() -> Self {
        Self {
            blob_root: None,
            max_message_bytes: fluxbee_sdk::payload::TEXT_V1_DEFAULT_MESSAGE_MAX_BYTES,
            message_overhead_bytes: fluxbee_sdk::blob::TEXT_V1_DEFAULT_OVERHEAD_BYTES,
        }
    }
}

/// An attachment and what the model gets of it, its bytes read and checked against its BlobRef
/// (FINDINGS A-56).
#[derive(Debug, Clone)]
pub struct ResolvedModelAttachment {
    pub blob_ref: BlobRef,
    pub content: AttachmentContent,
}

/// What the model gets of an attachment. A file it cannot take never fails the turn: it gets a line
/// that names the file and says why (the operator, 2026-12-07, FINDINGS A-451).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachmentContent {
    /// Its text; an attached mail's, its headers and its body (`mail_text`).
    Text(String),
    /// The text of an Office file, which no provider takes as it is: a Word document or an Excel
    /// workbook (`office_text`, FINDINGS A-504), `kind` naming which. Whole, or cut with a last line
    /// that says so.
    Converted {
        kind: &'static str,
        text: String,
    },
    Image {
        media_type: String,
        data: Vec<u8>,
    },
    /// Any other file. Which ones a model takes is its provider's matter (llm.rs).
    Document {
        media_type: String,
        data: Vec<u8>,
    },
    /// Nothing, for this reason.
    NotGiven(String),
}

#[derive(Debug, Clone)]
pub struct ResolvedModelInput {
    pub main_text: String,
    pub prompt_text: String,
    pub attachments: Vec<ResolvedModelAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModelContentPart {
    Text {
        text: String,
    },
    Image {
        media_type: String,
        filename: String,
        data_base64: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    Document {
        media_type: String,
        filename: String,
        data_base64: String,
    },
}

#[derive(Debug, Clone)]
pub struct ModelUserContentOptions {
    pub image_detail: Option<String>,
    pub max_text_chars: usize,
}

impl Default for ModelUserContentOptions {
    fn default() -> Self {
        Self {
            image_detail: Some("auto".to_string()),
            max_text_chars: DEFAULT_MAX_ATTACHMENT_TEXT_CHARS,
        }
    }
}

pub fn build_model_user_content_parts(input: &ResolvedModelInput) -> Vec<ModelContentPart> {
    build_model_user_content_parts_with_options(input, &ModelUserContentOptions::default())
}

/// The message's text, when it has one, and a part for each attachment.
pub fn build_model_user_content_parts_with_options(
    input: &ResolvedModelInput,
    options: &ModelUserContentOptions,
) -> Vec<ModelContentPart> {
    let mut parts = Vec::new();
    if !input.main_text.trim().is_empty() {
        parts.push(ModelContentPart::Text {
            text: input.main_text.clone(),
        });
    }
    let base64 = &base64::engine::general_purpose::STANDARD;
    for ResolvedModelAttachment { blob_ref, content } in &input.attachments {
        let label = format!(
            "{}, {}, blob {}",
            blob_ref.filename_original, blob_ref.mime, blob_ref.blob_name
        );
        parts.push(match content {
            AttachmentContent::Text(text) => ModelContentPart::Text {
                text: format!(
                    "Attachment ({label}):\n{}",
                    attachment_text(text, options.max_text_chars, blob_ref)
                ),
            },
            AttachmentContent::Converted { kind, text } => ModelContentPart::Text {
                text: format!(
                    "Attachment ({label}; the text of this {kind}):\n{}",
                    cut_text(text, options.max_text_chars, kind)
                ),
            },
            AttachmentContent::Image { media_type, data } => ModelContentPart::Image {
                media_type: media_type.clone(),
                filename: blob_ref.filename_original.clone(),
                data_base64: base64.encode(data),
                detail: options.image_detail.clone(),
            },
            AttachmentContent::Document { media_type, data } => ModelContentPart::Document {
                media_type: media_type.clone(),
                filename: blob_ref.filename_original.clone(),
                data_base64: base64.encode(data),
            },
            AttachmentContent::NotGiven(reason) => ModelContentPart::Text {
                text: not_given_line(&label, reason),
            },
        });
    }
    parts
}

/// What the model reads in the place of a file it does not get, `label` naming it.
pub(crate) fn not_given_line(label: &str, reason: &str) -> String {
    format!("Attachment ({label}), not given to you: {reason}.")
}

/// Leaves a line in the place of each file of `parts` that `refusal` is about, and says whether there
/// was any: the request is then asked again. Only the provider reads what a file holds, and it refuses
/// the whole request for one it cannot take: a PDF with a password, a broken image, one over 8000
/// pixels. It names that file; when it names none, a request longer than the model's context, every
/// file goes (FINDINGS A-451).
pub(crate) fn withhold_refused_files(
    parts: &mut [ModelContentPart],
    refusal: &ProviderError,
) -> bool {
    if !matches!(refusal.status, 400 | 413 | 422) {
        return false;
    }
    let named = refusal.refused_part();
    // Its words, without the path that names the part.
    let words = match refusal.message.split_once(": ") {
        Some((path, words)) if path.starts_with("messages.") => words,
        _ => refusal.message.as_str(),
    };
    let reason = format!(
        "the AI provider did not take it ({})",
        words.trim_end_matches('.')
    );
    let mut withheld = 0;
    for (place, part) in parts.iter_mut().enumerate() {
        if named.is_some_and(|named| named != place) {
            continue;
        }
        let label = match part {
            ModelContentPart::Text { .. } => continue,
            ModelContentPart::Image {
                filename,
                media_type,
                ..
            }
            | ModelContentPart::Document {
                filename,
                media_type,
                ..
            } => format!("{filename}, {media_type}"),
        };
        *part = ModelContentPart::Text {
            text: not_given_line(&label, &reason),
        };
        withheld += 1;
    }
    if withheld > 0 {
        tracing::warn!(error = %refusal, withheld,
            "the AI provider refused a message for its files; it is asked again without them");
    }
    withheld > 0
}

pub fn build_text_response_with_options(
    content: impl Into<String>,
    attachments: Vec<BlobRef>,
    options: &TextResponseOptions,
) -> Result<Value> {
    let content = content.into();
    let blob = blob_toolkit(options.blob_root.as_ref())
        .map_err(|err| AiSdkError::Protocol(err.to_string()))?;
    let payload = blob
        .build_text_v1_payload_with_limit(
            &content,
            attachments,
            options.max_message_bytes,
            options.message_overhead_bytes,
        )
        .map_err(AiSdkError::from)?;
    payload.to_value().map_err(AiSdkError::from)
}

/// Why a message cannot be read at all: its payload, or the blob of its own text. An attachment never
/// is (`AttachmentContent::NotGiven`).
#[derive(Debug, Clone, thiserror::Error)]
pub enum ModelInputPayloadError {
    #[error("invalid payload: {0}")]
    InvalidPayload(String),
    #[error("blob toolkit unavailable: {0}")]
    BlobToolkitUnavailable(String),
    #[error("blob not found: {0}")]
    BlobNotFound(String),
    #[error("blob io error: {0}")]
    BlobIo(String),
    #[error("blob too large: {0}")]
    BlobTooLarge(String),
    #[error("the text's blob is not text: {0}")]
    ContentNotText(String),
}

impl ModelInputPayloadError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPayload(_) => "invalid_payload",
            Self::BlobToolkitUnavailable(_) => "blob_toolkit_unavailable",
            Self::BlobNotFound(_) => "BLOB_NOT_FOUND",
            Self::BlobIo(_) => "BLOB_IO_ERROR",
            Self::BlobTooLarge(_) => "BLOB_TOO_LARGE",
            Self::ContentNotText(_) => "content_not_text",
        }
    }

    pub fn retryable(&self) -> bool {
        !matches!(
            self,
            Self::InvalidPayload(_) | Self::BlobTooLarge(_) | Self::ContentNotText(_)
        )
    }

    pub fn to_error_payload(&self) -> Value {
        serde_json::json!({
            "type": "error",
            "code": self.code(),
            "message": self.to_string(),
            "retryable": self.retryable()
        })
    }
}

pub async fn build_model_input_from_payload(
    payload: &Value,
) -> std::result::Result<String, ModelInputPayloadError> {
    let resolved =
        resolve_model_input_from_payload_with_options(payload, &ModelInputOptions::default())
            .await?;
    Ok(resolved.prompt_text)
}

pub async fn build_model_input_from_payload_with_options(
    payload: &Value,
    options: &ModelInputOptions,
) -> std::result::Result<String, ModelInputPayloadError> {
    let resolved = resolve_model_input_from_payload_with_options(payload, options).await?;
    Ok(resolved.prompt_text)
}

pub async fn resolve_model_input_from_payload(
    payload: &Value,
) -> std::result::Result<ResolvedModelInput, ModelInputPayloadError> {
    resolve_model_input_from_payload_with_options(payload, &ModelInputOptions::default()).await
}

pub async fn resolve_model_input_from_payload_with_options(
    payload: &Value,
    options: &ModelInputOptions,
) -> std::result::Result<ResolvedModelInput, ModelInputPayloadError> {
    let is_text_v1 = payload
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|v| v.eq_ignore_ascii_case("text"));
    if !is_text_v1 {
        let main_text = extract_text(payload).unwrap_or_default();
        return Ok(ResolvedModelInput {
            prompt_text: main_text.clone(),
            main_text,
            attachments: Vec::new(),
        });
    }

    let text_payload = TextV1Payload::from_value(payload).map_err(|err| {
        ModelInputPayloadError::InvalidPayload(format!("Invalid text/v1 payload: {err}"))
    })?;

    let blob = blob_toolkit(options.blob_root.as_ref())?;
    if let Some(wait) = options.blob_wait {
        // Those it reads: its text's, and the files it gives the model. One that does not come is
        // read as one that is not here.
        let awaited = text_payload
            .content_ref
            .iter()
            .chain(
                text_payload
                    .attachments
                    .iter()
                    .filter(|file| file.size <= options.max_attachment_bytes)
                    .take(options.max_attachments),
            )
            .cloned()
            .collect::<Vec<_>>();
        if !awaited.is_empty() {
            let cfg = blob_config(options.blob_root.as_ref());
            crate::turn_files::wait_for_files(&cfg, &awaited, wait).await;
        }
    }
    let main_text = if let Some(inline) = text_payload.content {
        inline
    } else if let Some(content_ref) = text_payload.content_ref {
        validate_content_ref(&content_ref, options.max_attachment_bytes)?;
        load_blob_text(&blob, &content_ref, "content_ref").await?
    } else {
        String::new()
    };

    let mut resolved_attachments = Vec::new();
    let mut attachment_blocks = Vec::new();
    let mut given = 0;
    for (idx, attachment) in text_payload.attachments.iter().enumerate() {
        let content = if given == options.max_attachments {
            AttachmentContent::NotGiven(format!(
                "only the first {} files of a message are",
                options.max_attachments
            ))
        } else {
            read_attachment(&blob, attachment, options).await
        };
        let body = match &content {
            AttachmentContent::Text(text) => {
                attachment_text(text, options.max_attachment_text_chars, attachment)
            }
            AttachmentContent::Converted { kind, text } => format!(
                "[the text of this {kind}]\n{}",
                cut_text(text, options.max_attachment_text_chars, kind)
            ),
            AttachmentContent::NotGiven(reason) => format!("[not given to you: {reason}]"),
            AttachmentContent::Image { .. } | AttachmentContent::Document { .. } => String::new(),
        };
        if let AttachmentContent::NotGiven(reason) = &content {
            // Without its name, which is the person's, nor its blob's (FINDINGS A-106).
            tracing::info!(mime = %attachment.mime, size = attachment.size, reason = %reason,
                "an attachment is not given to the model");
        } else {
            given += 1;
        }
        let mut block = format!(
            "[attachment #{}: {} | {} | {} | blob {}]",
            idx + 1,
            attachment.filename_original,
            attachment.mime,
            attachment.size,
            attachment.blob_name
        );
        if !body.is_empty() {
            block.push('\n');
            block.push_str(&body);
        }
        block.push_str("\n[attachment_end]");
        attachment_blocks.push(block);
        resolved_attachments.push(ResolvedModelAttachment {
            blob_ref: attachment.clone(),
            content,
        });
    }

    if attachment_blocks.is_empty() {
        return Ok(ResolvedModelInput {
            prompt_text: main_text.clone(),
            main_text,
            attachments: resolved_attachments,
        });
    }

    let mut prompt_text = String::new();
    prompt_text.push_str(&main_text);
    prompt_text.push_str("\n\n--- attachments ---\n");
    prompt_text.push_str(&attachment_blocks.join("\n\n"));
    prompt_text.push_str("\n--- end attachments ---");
    Ok(ResolvedModelInput {
        main_text,
        prompt_text,
        attachments: resolved_attachments,
    })
}

/// What the model gets of `attachment`, read from its blob.
async fn read_attachment(
    blob: &BlobToolkit,
    attachment: &BlobRef,
    options: &ModelInputOptions,
) -> AttachmentContent {
    if attachment.size > options.max_attachment_bytes {
        return AttachmentContent::NotGiven(format!(
            "it is over {} MB, the most a file may have",
            options.max_attachment_bytes / (1024 * 1024)
        ));
    }
    match read_blob_bytes(blob, attachment, "attachments[]").await {
        Ok(data) => attachment_content(
            &attachment.mime,
            data,
            options.multimodal,
            options.max_attachment_text_chars,
        ),
        Err(err) => {
            // The code alone: the error names the blob, which is the permission to read it (A-106).
            tracing::warn!(code = err.code(), mime = %attachment.mime, size = attachment.size,
                "an attachment's blob was not read");
            AttachmentContent::NotGiven("its file could not be read in this hive".to_string())
        }
    }
}

/// What the model gets of a file of type `mime` that holds `data`. Its bytes say what it is before
/// its type does: mail programs send a PDF or a CSV as `application/octet-stream`, a CSV as Excel's
/// type and a photo as `image/jpg`. A Word document or an Excel workbook goes as its text, cut at
/// `max_chars`, to any agent; an old binary Office file, or one with a password, as the reason it is
/// not read (`office_text`, FINDINGS A-504).
fn attachment_content(
    mime: &str,
    data: Vec<u8>,
    multimodal: bool,
    max_chars: usize,
) -> AttachmentContent {
    if mime == MAIL_MIME {
        if let Some(text) = mail_text(&data) {
            return AttachmentContent::Text(text);
        }
    }
    match office_text(&data, max_chars) {
        Some(OfficeRead::Text { kind, text }) => {
            return AttachmentContent::Converted { kind, text }
        }
        Some(OfficeRead::NotRead(reason)) => return AttachmentContent::NotGiven(reason),
        None => {}
    }
    let known = known_media_type(&data);
    if known.is_none() && (is_textual_mime(mime) || reads_as_text(&data)) {
        return AttachmentContent::Text(String::from_utf8_lossy(&data).into_owned());
    }
    if !multimodal {
        return AttachmentContent::NotGiven("this agent reads only text files".to_string());
    }
    let media_type = known.unwrap_or(mime).to_string();
    if !is_supported_image_mime(&media_type) {
        return AttachmentContent::Document { media_type, data };
    }
    if data.len() > MAX_IMAGE_BYTES {
        return AttachmentContent::NotGiven(
            "it is an image over 7.5 MB, the most a model takes".to_string(),
        );
    }
    AttachmentContent::Image { media_type, data }
}

/// The type of the files a model takes as they are, by their first bytes.
fn known_media_type(data: &[u8]) -> Option<&'static str> {
    match data {
        [b'%', b'P', b'D', b'F', b'-', ..] => Some("application/pdf"),
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// Whether `data` is text whatever its type says: UTF-8 with no NUL byte, as ai.generic's `read_blob`
/// judges it.
fn reads_as_text(data: &[u8]) -> bool {
    !data.contains(&0) && std::str::from_utf8(data).is_ok()
}

/// An attached mail as the model reads it: who wrote it, to whom, when, its subject, its text and the
/// names of its files. Its raw form is MIME: encoded parts, most of it the base64 of its files.
fn mail_text(raw: &[u8]) -> Option<String> {
    let mail = MessageParser::default().parse(raw)?;
    let people = |header: Option<&Address>| {
        header.map(|header| {
            header
                .iter()
                .map(|person| match (person.name(), person.address()) {
                    (Some(name), Some(address)) => format!("{name} <{address}>"),
                    (name, address) => name.or(address).unwrap_or_default().to_string(),
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
    };
    let mut text = String::new();
    for (name, value) in [
        ("From", people(mail.from())),
        ("To", people(mail.to())),
        ("Cc", people(mail.cc())),
        ("Date", mail.date().map(|date| date.to_rfc822())),
        ("Subject", mail.subject().map(str::to_string)),
    ] {
        if let Some(value) = value.filter(|value| !value.trim().is_empty()) {
            text.push_str(&format!("{name}: {value}\n"));
        }
    }
    for part in (0..mail.text_body_count()).filter_map(|index| mail.body_text(index)) {
        text.push('\n');
        text.push_str(part.replace("\r\n", "\n").trim_end());
        text.push('\n');
    }
    let files = mail
        .attachments()
        .map(|file| file.attachment_name().unwrap_or("one with no name"))
        .collect::<Vec<_>>();
    if !files.is_empty() {
        text.push_str(&format!(
            "\n[files of this mail, not given to you: {}]\n",
            files.join(", ")
        ));
    }
    Some(text.trim_end().to_string()).filter(|text| !text.is_empty())
}

/// The hive's blob, the same root as the turn's files (`BlobConfig::default`, FINDINGS A-499), or
/// `blob_root_override` (a test's).
fn blob_config(blob_root_override: Option<&PathBuf>) -> BlobConfig {
    let mut cfg = BlobConfig::default();
    if let Some(root) = blob_root_override {
        cfg.blob_root = root.clone();
    }
    cfg
}

/// The store of `blob_config`.
fn blob_toolkit(
    blob_root_override: Option<&PathBuf>,
) -> std::result::Result<BlobToolkit, ModelInputPayloadError> {
    BlobToolkit::new(blob_config(blob_root_override))
        .map_err(|err| ModelInputPayloadError::BlobToolkitUnavailable(err.to_string()))
}

async fn load_blob_text(
    blob: &BlobToolkit,
    blob_ref: &BlobRef,
    field: &str,
) -> std::result::Result<String, ModelInputPayloadError> {
    let data = read_blob_bytes(blob, blob_ref, field).await?;
    Ok(String::from_utf8_lossy(&data).to_string())
}

/// Reads a blob checked against its BlobRef (FINDINGS A-56): one not here is not waited for, which
/// `ModelInputOptions::blob_wait` did before.
async fn read_blob_bytes(
    blob: &BlobToolkit,
    blob_ref: &BlobRef,
    field: &str,
) -> std::result::Result<Vec<u8>, ModelInputPayloadError> {
    blob.read_blob_async(blob_ref).await.map_err(|err| {
        if matches!(err, fluxbee_sdk::blob::BlobError::NotFound(_)) {
            ModelInputPayloadError::BlobNotFound(format!(
                "Failed to resolve {field} blob '{}': {}",
                blob_ref.blob_name, err
            ))
        } else {
            ModelInputPayloadError::BlobIo(format!(
                "Failed to read {field} blob '{}': {}",
                blob_ref.blob_name, err
            ))
        }
    })
}

/// The types that are text. Any other file is text by its bytes (`reads_as_text`). A CSV or an HTML
/// file sent as a document failed the whole message on Anthropic (FINDINGS A-111).
fn is_textual_mime(mime: &str) -> bool {
    mime.starts_with("text/") || mime == "application/json"
}

/// Image MIMEs both providers' vision APIs accept (audit B3): the OpenAI-only png/jpeg/webp set
/// misrouted image/gif to a Document part, which the Anthropic adapter then rejected with a
/// misleading "unsupported document" error even though its image arm accepts gif. Keep this the
/// single provider-neutral gate — both OpenAI vision and Anthropic Messages accept these four.
fn is_supported_image_mime(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    )
}

/// An attachment's text as the model reads it: whole, or cut at `max_chars` with a last line that
/// says so, names its blob, which holds all of it, and gives the byte offset of the text where the
/// cut is, to read on from (agent-tools-v1 §6.2.1: ai.generic's `read_blob` reads the rest, in the
/// same bytes: the text decoded as here). The line names no tool: SY.frontdesk.gov reads its
/// attachments here too, and has none. A mail's blob is not this text (`mail_text`), so it gives no
/// offset.
fn attachment_text(text: &str, max_chars: usize, blob_ref: &BlobRef) -> String {
    let blob_name = &blob_ref.blob_name;
    match text.char_indices().nth(max_chars) {
        None => text.to_string(),
        Some((cut, _)) if blob_ref.mime == MAIL_MIME => {
            format!(
                "{}\n[cut at {max_chars} characters of the mail's text]",
                &text[..cut]
            )
        }
        Some((cut, _)) => format!(
            "{}\n[cut at {max_chars} characters: the whole text is the blob {blob_name}; read on \
             from offset {cut}]",
            &text[..cut]
        ),
    }
}

/// Whether `content_ref`, the blob of the message's own text, can be read.
fn validate_content_ref(
    content_ref: &BlobRef,
    max_bytes: u64,
) -> std::result::Result<(), ModelInputPayloadError> {
    if content_ref.size > max_bytes {
        return Err(ModelInputPayloadError::BlobTooLarge(format!(
            "content_ref '{}' has {} bytes, over {max_bytes}",
            content_ref.blob_name, content_ref.size
        )));
    }
    if !is_textual_mime(&content_ref.mime) {
        return Err(ModelInputPayloadError::ContentNotText(format!(
            "content_ref '{}' is '{}'",
            content_ref.blob_name, content_ref.mime
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxbee_sdk::blob::BlobRef;
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    use tokio::fs as tokio_fs;
    use tokio::time::{sleep, Duration};

    fn temp_blob_root() -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("fluxbee-ai-sdk-payload-{nanos}-{seq}"))
    }

    #[tokio::test]
    async fn model_input_uses_inline_content_for_text_v1() {
        let payload = json!({
            "type": "text",
            "content": "hello world",
            "attachments": []
        });
        let result = build_model_input_from_payload(&payload)
            .await
            .expect("inline should parse");
        assert_eq!(result, "hello world");
    }

    #[tokio::test]
    async fn model_input_rejects_invalid_text_v1_contract() {
        let payload = json!({
            "type": "text",
            "attachments": []
        });
        let err = build_model_input_from_payload(&payload)
            .await
            .expect_err("contract must fail");
        assert_eq!(err.code(), "invalid_payload");
        assert!(!err.retryable());
    }

    #[tokio::test]
    async fn model_input_falls_back_to_extract_text_for_non_text_v1() {
        let payload = json!({"kind": "unknown"});
        let result = build_model_input_from_payload(&payload)
            .await
            .expect("fallback should not fail");
        assert_eq!(result, "");
    }

    /// The text/v1 payload "hello" with `files` (name, type, bytes) in the blob store at `root`.
    fn with_files(root: &Path, files: &[(&str, &str, &[u8])]) -> Value {
        let toolkit = blob_toolkit(Some(&root.to_path_buf())).expect("toolkit");
        let attachments = files
            .iter()
            .map(|(name, mime, bytes)| {
                let blob = toolkit.put_bytes(bytes, name, mime).expect("put");
                toolkit.promote(&blob).expect("promote");
                blob
            })
            .collect();
        TextV1Payload::new("hello", attachments)
            .to_value()
            .expect("payload")
    }

    fn texts(parts: &[ModelContentPart]) -> Vec<&str> {
        parts
            .iter()
            .filter_map(|part| match part {
                ModelContentPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// FINDINGS A-451: a file over the limit, past the count, with no blob, or not text on an agent
    /// that reads only text, is a line that names it and says why; the rest of the message goes.
    #[tokio::test]
    async fn a_file_the_model_does_not_get_is_a_line_and_the_turn_runs() {
        let root = temp_blob_root();
        let mut payload = with_files(
            &root,
            &[
                ("a.txt", "text/plain", b"one"),
                ("photo.png", "image/png", b"\x89PNG\r\n\x1a\n\0"),
                ("b.txt", "text/plain", b"two"),
                ("c.txt", "text/plain", b"three"),
            ],
        );
        let files = payload["attachments"].as_array_mut().expect("attachments");
        let mut big = files[0].clone();
        big["size"] = json!(11 * 1024 * 1024);
        let mut missing = files[0].clone();
        missing["blob_name"] = json!("gone_0123456789abcdef.txt");
        files.splice(0..0, [big, missing]);
        let resolved = resolve_model_input_from_payload_with_options(
            &payload,
            &ModelInputOptions {
                max_attachments: 2,
                blob_root: Some(root.clone()),
                ..ModelInputOptions::default()
            },
        )
        .await
        .expect("the turn runs");
        let parts = build_model_user_content_parts(&resolved);
        let texts = texts(&parts);
        assert_eq!(texts.len(), 7, "{texts:?}");
        assert_eq!(texts[0], "hello");
        for (text, end) in texts[1..].iter().zip([
            "not given to you: it is over 10 MB, the most a file may have.",
            "not given to you: its file could not be read in this hive.",
            "\none",
            "not given to you: this agent reads only text files.",
            "\ntwo",
            "not given to you: only the first 2 files of a message are.",
        ]) {
            assert!(text.ends_with(end), "{text}");
        }
        assert!(texts[4].starts_with("Attachment (photo.png, image/png, blob photo_"));
        // SY.frontdesk.gov's model reads the prompt, not the parts.
        assert!(resolved
            .prompt_text
            .contains("]\n[not given to you: this agent reads only text files]\n"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// A file's bytes say what it is before its type does: mail programs send a PDF, a CSV and a
    /// photo under other types.
    #[test]
    fn a_file_is_what_its_bytes_say() {
        let content =
            |mime: &str, data: &[u8]| attachment_content(mime, data.to_vec(), true, 1_000);
        let octets = "application/octet-stream";
        assert!(matches!(
            content(octets, b"%PDF-1.7 x"),
            AttachmentContent::Document { media_type, .. } if media_type == "application/pdf"
        ));
        assert!(matches!(
            content("image/jpg", b"\xff\xd8\xff\xe0"),
            AttachmentContent::Image { media_type, .. } if media_type == "image/jpeg"
        ));
        for (mime, data) in [
            ("application/vnd.ms-excel", "month;sales\n"),
            ("text/calendar", "BEGIN:VCALENDAR\n"),
            (octets, "plain"),
        ] {
            assert_eq!(
                content(mime, data.as_bytes()),
                AttachmentContent::Text(data.to_string())
            );
        }
        assert!(matches!(
            content("application/zip", b"PK\x03\x04\0"),
            AttachmentContent::Document { media_type, .. } if media_type == "application/zip"
        ));
        let mut photo = b"\xff\xd8\xff".to_vec();
        photo.resize(MAX_IMAGE_BYTES + 1, 0);
        assert!(matches!(
            attachment_content("image/jpeg", photo, true, 1_000),
            AttachmentContent::NotGiven(reason) if reason.contains("7.5 MB")
        ));
    }

    /// An attached mail goes as its headers, its text decoded and the names of its files, never as
    /// its MIME; cut, it gives no offset, since its blob is not that text.
    #[test]
    fn an_attached_mail_goes_as_its_text() {
        let raw = concat!(
            "From: Ana <ana@acme.example>\r\nTo: pedro@acme.example\r\n",
            "Date: Mon, 7 Dec 2026 10:00:00 -0300\r\nSubject: =?utf-8?Q?Reuni=C3=B3n?=\r\n",
            "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n",
            "--b\r\nContent-Type: text/plain; charset=utf-8\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\nTm9zIHZlbW9zIG1hw7FhbmE=\r\n",
            "--b\r\nContent-Type: application/pdf; name=f.pdf\r\n",
            "Content-Disposition: attachment; filename=f.pdf\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--b--\r\n",
        );
        let AttachmentContent::Text(text) =
            attachment_content(MAIL_MIME, raw.as_bytes().to_vec(), false, 1_000)
        else {
            panic!("a text");
        };
        assert!(
            text.starts_with("From: Ana <ana@acme.example>\nTo: pedro@acme.example\nDate: "),
            "{text}"
        );
        assert!(
            text.ends_with(
                "\nSubject: Reunión\n\nNos vemos mañana\n\n[files of this mail, not given to you: f.pdf]"
            ),
            "{text}"
        );
        let mail = blob_ref("reunion_0123456789abcdef.eml", MAIL_MIME, "reunion.eml");
        assert_eq!(
            attachment_text(&text, 4, &mail),
            "From\n[cut at 4 characters of the mail's text]"
        );
    }

    fn blob_ref(blob_name: &str, mime: &str, filename: &str) -> BlobRef {
        BlobRef {
            ref_type: "blob_ref".to_string(),
            blob_name: blob_name.to_string(),
            size: 4,
            mime: mime.to_string(),
            filename_original: filename.to_string(),
            spool_day: "2026-03-31".to_string(),
        }
    }

    #[tokio::test]
    async fn model_input_returns_blob_not_found_for_missing_content_ref() {
        let payload = json!({
            "type": "text",
            "content_ref": {
                "type": "blob_ref",
                "blob_name": "missing_0123456789abcdef.txt",
                "size": 12,
                "mime": "text/plain",
                "filename_original": "missing.txt",
                "spool_day": "2026-03-31"
            },
            "attachments": []
        });
        let root = temp_blob_root();
        let options = ModelInputOptions {
            blob_root: Some(root.clone()),
            ..ModelInputOptions::default()
        };
        let err = build_model_input_from_payload_with_options(&payload, &options)
            .await
            .expect_err("missing blob must fail");
        assert_eq!(err.code(), "BLOB_NOT_FOUND");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A message's text in a blob that comes after it, as from another hive, is waited for
    /// (`blob_wait`, FINDINGS A-338).
    #[tokio::test]
    async fn model_input_waits_for_a_content_ref_that_comes_late() {
        let root = temp_blob_root();
        let toolkit = blob_toolkit(Some(&root)).expect("toolkit");
        // The real name and size of these bytes (read_blob checks them), staged in a scratch root.
        let scratch_root = temp_blob_root();
        let blob_ref = blob_toolkit(Some(&scratch_root))
            .expect("scratch toolkit")
            .put_bytes(b"hello, late", "late.txt", "text/plain")
            .expect("name the late blob");
        let _ = std::fs::remove_dir_all(&scratch_root);
        let target = toolkit.resolve(&blob_ref);
        std::fs::create_dir_all(
            target
                .parent()
                .expect("target parent must exist for test setup"),
        )
        .expect("create target parent");
        let delayed_path = target.clone();
        tokio::spawn(async move {
            sleep(Duration::from_millis(40)).await;
            let _ = tokio_fs::write(&delayed_path, b"hello, late").await;
        });

        let payload = json!({
            "type": "text",
            "content_ref": {
                "type": "blob_ref",
                "blob_name": blob_ref.blob_name,
                "size": blob_ref.size,
                "mime": blob_ref.mime,
                "filename_original": blob_ref.filename_original,
                "spool_day": blob_ref.spool_day
            },
            "attachments": []
        });
        let options = ModelInputOptions {
            blob_wait: Some(Duration::from_secs(2)),
            blob_root: Some(root.clone()),
            ..ModelInputOptions::default()
        };
        let out = build_model_input_from_payload_with_options(&payload, &options)
            .await
            .expect("retry should resolve late blob");
        assert_eq!(out, "hello, late");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Each attachment makes one part, of its kind: text, an image, a document with its own type and
    /// name (a provider that does not take it says so, llm.rs). A Word document or an Excel workbook
    /// is text (`an_office_file_goes_as_its_text_to_any_agent`).
    #[tokio::test]
    async fn each_attachment_is_one_part_of_its_kind() {
        const ODT: &str = "application/vnd.oasis.opendocument.text";
        let root = temp_blob_root();
        let payload = with_files(
            &root,
            &[
                ("notes.txt", "text/plain", b"linea uno"),
                ("image.png", "image/png", b"\x89PNG\r\n\x1a\n\0"),
                ("plan.odt", ODT, b"PK\x03\x04\0"),
            ],
        );
        let resolved = resolve_model_input_from_payload_with_options(
            &payload,
            &ModelInputOptions {
                multimodal: true,
                blob_root: Some(root.clone()),
                ..ModelInputOptions::default()
            },
        )
        .await
        .expect("resolved");
        assert!(resolved.prompt_text.contains("--- attachments ---"));
        assert!(resolved.prompt_text.contains("linea uno"));
        let parts = build_model_user_content_parts_with_options(
            &resolved,
            &ModelUserContentOptions {
                image_detail: Some("high".to_string()),
                ..ModelUserContentOptions::default()
            },
        );
        assert_eq!(parts.len(), 4, "{parts:?}");
        assert!(matches!(&parts[0], ModelContentPart::Text { text } if text == "hello"));
        assert!(
            matches!(&parts[1], ModelContentPart::Text { text } if text.ends_with("linea uno"))
        );
        assert!(matches!(
            &parts[2],
            ModelContentPart::Image { media_type, filename, data_base64, detail }
                if media_type == "image/png" && !filename.is_empty() && !data_base64.is_empty()
                    && detail.as_deref() == Some("high")
        ));
        assert!(matches!(
            &parts[3],
            ModelContentPart::Document { media_type, filename, data_base64 }
                if media_type == ODT && filename == "plan.odt" && !data_base64.is_empty()
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    /// FINDINGS A-504: a Word document or an Excel workbook goes as its text, to an agent that reads
    /// only text too, under whatever type the mail program gives it; the prompt and the model's parts
    /// say what it was. Its cut line gives no offset to read on from: its blob is the file. An old
    /// .xls goes as the reason it is not read.
    #[tokio::test]
    async fn an_office_file_goes_as_its_text_to_any_agent() {
        let root = temp_blob_root();
        let docx = crate::office_text::test_files::docx(
            "<w:p><w:r><w:t>Precio: USD 1.200</w:t></w:r></w:p>",
        );
        let xls = crate::office_text::test_files::old_xls();
        let payload = with_files(
            &root,
            &[
                ("contrato.docx", "application/octet-stream", docx.as_slice()),
                ("ventas.xls", "application/vnd.ms-excel", xls.as_slice()),
            ],
        );
        let docx_blob = payload["attachments"][0]["blob_name"]
            .as_str()
            .expect("the docx's blob")
            .to_string();
        let word = |text: &str| AttachmentContent::Converted {
            kind: "Word document",
            text: text.to_string(),
        };
        for multimodal in [false, true] {
            let resolved = resolve_model_input_from_payload_with_options(
                &payload,
                &ModelInputOptions {
                    multimodal,
                    blob_root: Some(root.clone()),
                    ..ModelInputOptions::default()
                },
            )
            .await
            .expect("resolved");
            assert_eq!(resolved.attachments[0].content, word("Precio: USD 1.200"));
            assert!(
                matches!(&resolved.attachments[1].content,
                    AttachmentContent::NotGiven(reason) if reason.contains("old binary form")),
                "{:?}",
                resolved.attachments[1].content
            );
            assert!(
                resolved.prompt_text.contains(&format!(
                    "| blob {docx_blob}]\n[the text of this Word document]\nPrecio: USD 1.200\n\
                     [attachment_end]"
                )),
                "{}",
                resolved.prompt_text
            );
            let parts = build_model_user_content_parts(&resolved);
            let texts = texts(&parts);
            assert_eq!(texts.len(), 3, "{texts:?}");
            assert_eq!(
                texts[1],
                format!(
                    "Attachment (contrato.docx, application/octet-stream, blob {docx_blob}; the \
                     text of this Word document):\nPrecio: USD 1.200"
                )
            );
            assert!(
                texts[2].ends_with("which is not read: ask for it as .docx or .xlsx, or as a PDF."),
                "{}",
                texts[2]
            );
        }
        let cut = "Precio\n[cut at 6 characters of the Word document's text]";
        let resolved = resolve_model_input_from_payload_with_options(
            &payload,
            &ModelInputOptions {
                max_attachment_text_chars: 6,
                blob_root: Some(root.clone()),
                ..ModelInputOptions::default()
            },
        )
        .await
        .expect("resolved");
        assert_eq!(resolved.attachments[0].content, word(cut));
        assert!(
            resolved.prompt_text.contains(&format!(
                "[the text of this Word document]\n{cut}\n[attachment_end]"
            )),
            "{}",
            resolved.prompt_text
        );
        let parts = build_model_user_content_parts_with_options(
            &resolved,
            &ModelUserContentOptions {
                max_text_chars: 6,
                ..ModelUserContentOptions::default()
            },
        );
        assert!(texts(&parts)[1].ends_with(&format!("):\n{cut}")));
        let _ = std::fs::remove_dir_all(root);
    }

    /// FINDINGS A-111: a CSV or an HTML attachment reaches the model as text, as txt, md and json
    /// do, never as a document part (Anthropic takes only PDF documents, and one other document
    /// failed the whole message). It is text with multimodal off too. Every attachment shows its
    /// blob name.
    #[tokio::test]
    async fn csv_and_html_attachments_reach_the_model_as_text_with_their_blob_names() {
        let root = temp_blob_root();
        let toolkit = blob_toolkit(Some(&root)).expect("toolkit");
        let csv = toolkit
            .put_bytes(b"month,sales\njanuary,10\n", "ventas.csv", "text/csv")
            .expect("csv");
        let html = toolkit
            .put_bytes(b"<p>hello</p>", "pagina.html", "text/html")
            .expect("html");
        for blob in [&csv, &html] {
            toolkit.promote(blob).expect("promote");
        }
        let payload = json!({
            "type": "text",
            "content": "look",
            "attachments": [csv, html]
        });
        for multimodal in [false, true] {
            let options = ModelInputOptions {
                multimodal,
                blob_root: Some(root.clone()),
                ..ModelInputOptions::default()
            };
            let resolved = resolve_model_input_from_payload_with_options(&payload, &options)
                .await
                .expect("text attachments");
            assert_eq!(
                resolved.attachments[0].content,
                AttachmentContent::Text("month,sales\njanuary,10\n".to_string())
            );
            assert_eq!(
                resolved.attachments[1].content,
                AttachmentContent::Text("<p>hello</p>".to_string())
            );
            assert!(resolved.prompt_text.contains(&format!(
                "[attachment #1: ventas.csv | text/csv | {} | blob {}]\nmonth,sales",
                csv.size, csv.blob_name
            )));
            let parts = build_model_user_content_parts(&resolved);
            assert_eq!(parts.len(), 3);
            assert!(
                parts
                    .iter()
                    .all(|part| matches!(part, ModelContentPart::Text { .. })),
                "{parts:?}"
            );
            assert!(matches!(
                &parts[2],
                ModelContentPart::Text { text }
                    if text == &format!("Attachment (pagina.html, text/html, blob {}):\n<p>hello</p>", html.blob_name)
            ));
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// An attachment's text cut for the model says where it was cut, names the blob that holds all
    /// of it and gives the byte offset to read on from, in the prompt and in the model's parts
    /// alike. It names no tool.
    #[tokio::test]
    async fn an_attachment_cut_for_the_model_says_so_and_names_its_blob() {
        let root = temp_blob_root();
        let toolkit = blob_toolkit(Some(&root)).expect("toolkit");
        let notes = toolkit
            .put_bytes("naïve one two".as_bytes(), "notas.txt", "text/plain")
            .expect("notes");
        toolkit.promote(&notes).expect("promote");
        // Five characters, six bytes: "ï" takes two.
        let cut_line = format!(
            "naïve\n[cut at 5 characters: the whole text is the blob {}; read on from offset 6]",
            notes.blob_name
        );
        assert_eq!("naïve one two".get(6..), Some(" one two"));
        let options = ModelInputOptions {
            max_attachment_text_chars: 5,
            blob_root: Some(root.clone()),
            ..ModelInputOptions::default()
        };
        let resolved = resolve_model_input_from_payload_with_options(
            &json!({"type": "text", "content": "read", "attachments": [notes]}),
            &options,
        )
        .await
        .expect("resolved");
        assert!(
            resolved.prompt_text.contains(&cut_line),
            "{}",
            resolved.prompt_text
        );
        let parts = build_model_user_content_parts_with_options(
            &resolved,
            &ModelUserContentOptions {
                max_text_chars: 5,
                ..ModelUserContentOptions::default()
            },
        );
        assert!(matches!(&parts[1], ModelContentPart::Text { text } if text.ends_with(&cut_line)));
        // The frontdesk reads the same line, and has no read_blob: it names no tool.
        assert!(!resolved.prompt_text.contains("read_blob"));
        // Text within the limit goes whole, with no line.
        assert_eq!(
            attachment_text(
                "café",
                4,
                &blob_ref("x_0123456789abcdef.txt", "text/plain", "x.txt")
            ),
            "café"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn text_response_offloads_large_content_to_content_ref() {
        let root = temp_blob_root();
        let options = TextResponseOptions {
            blob_root: Some(root.clone()),
            max_message_bytes: 128,
            message_overhead_bytes: 64,
        };
        let large = "x".repeat(2048);
        let payload = build_text_response_with_options(large, vec![], &options)
            .expect("offload should succeed");
        let text = TextV1Payload::from_value(&payload).expect("payload parse");
        assert!(text.content.is_none());
        assert!(text.content_ref.is_some());
        let _ = std::fs::remove_dir_all(root);
    }
}
