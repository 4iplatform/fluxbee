//! A mail's attachments taken to blobs within text/v1's bounds and types
//! (`io_common::text_v1_blob`: 8 attachments, 20 MiB each, 40 MiB in all, its allowed types;
//! docs/digital-executive-v1-stage-4.md §3.2, §12.6). The rest are named in the text as skipped;
//! the inline images an HTML body shows (a Content-ID it references) are skipped silently.

use fluxbee_sdk::blob::{BlobRef, BlobToolkit};
use io_common::text_v1_blob::{InboundAttachmentInput, IoTextBlobConfig};

use crate::parse::{MailAttachment, ParsedMail};

/// Why an attachment was not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// Its type is not among text/v1's (Word and Excel files, for one: §12.6).
    Type,
    /// Larger than one attachment may be.
    TooLarge { max_bytes: u64 },
    /// Past the number of attachments one message carries.
    TooMany { max: usize },
    /// Past the bytes all of a message's attachments may add up to.
    OverTotal { max_bytes: u64 },
    /// The blob store refused it.
    NotStored { error: String },
}

/// An attachment named in the text as skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedAttachment {
    pub name: String,
    pub mime: String,
    pub reason: SkipReason,
}

impl SkippedAttachment {
    /// The line the text names it with: `[attachment skipped: contract.docx (application/…)]`,
    /// with the bound it broke when that is the reason.
    pub fn line(&self) -> String {
        let why = match &self.reason {
            SkipReason::Type => String::new(),
            SkipReason::TooLarge { max_bytes } => {
                format!(": larger than {}", mebibytes(*max_bytes))
            }
            SkipReason::TooMany { max } => format!(": more than {max} attachments"),
            SkipReason::OverTotal { max_bytes } => {
                format!(": over {} in all", mebibytes(*max_bytes))
            }
            SkipReason::NotStored { .. } => ": it could not be stored".to_string(),
        };
        format!("[attachment skipped: {} ({}){why}]", self.name, self.mime)
    }
}

fn mebibytes(bytes: u64) -> String {
    format!("{} MiB", bytes / (1024 * 1024))
}

/// Which attachments are taken (indexes into `ParsedMail::attachments`, in the mail's order),
/// which are skipped and named, and how many inline images were skipped silently.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttachmentPlan {
    pub take: Vec<usize>,
    pub skipped: Vec<SkippedAttachment>,
    pub inline_skipped: usize,
}

/// The attachments stored as blobs, and the ones skipped.
#[derive(Debug, Clone, Default)]
pub struct StoredAttachments {
    pub blobs: Vec<BlobRef>,
    pub skipped: Vec<SkippedAttachment>,
    pub inline_skipped: usize,
}

impl StoredAttachments {
    /// The blobs as text/v1's attachments.
    pub fn inputs(&self) -> Vec<InboundAttachmentInput> {
        self.blobs
            .iter()
            .cloned()
            .map(|blob_ref| InboundAttachmentInput { blob_ref })
            .collect()
    }
}

/// Whether an HTML body shows `attachment` inline: its Content-ID is referenced (`cid:<id>`).
fn shown_inline(attachment: &MailAttachment, html: Option<&str>) -> bool {
    let (Some(id), Some(html)) = (attachment.content_id.as_deref(), html) else {
        return false;
    };
    html.to_ascii_lowercase()
        .contains(&format!("cid:{}", id.to_ascii_lowercase()))
}

fn normalize_mime(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// The plan for `mail`'s attachments under `bounds`: in the mail's order, an inline image is
/// skipped silently; one of a type text/v1 does not take, one too large, one past the count or
/// one past the total is named.
pub fn plan_attachments(mail: &ParsedMail, bounds: &IoTextBlobConfig) -> AttachmentPlan {
    let allowed: Vec<String> = bounds
        .allowed_mimes
        .iter()
        .map(|mime| normalize_mime(mime))
        .collect();
    let mut plan = AttachmentPlan::default();
    let mut total: u64 = 0;
    for (index, attachment) in mail.attachments.iter().enumerate() {
        if shown_inline(attachment, mail.html.as_deref()) {
            plan.inline_skipped += 1;
            continue;
        }
        let size = attachment.bytes.len() as u64;
        let reason = if !allowed.contains(&normalize_mime(&attachment.mime)) {
            Some(SkipReason::Type)
        } else if size > bounds.max_attachment_bytes {
            Some(SkipReason::TooLarge {
                max_bytes: bounds.max_attachment_bytes,
            })
        } else if plan.take.len() >= bounds.max_attachments {
            Some(SkipReason::TooMany {
                max: bounds.max_attachments,
            })
        } else if total.saturating_add(size) > bounds.max_total_attachment_bytes {
            Some(SkipReason::OverTotal {
                max_bytes: bounds.max_total_attachment_bytes,
            })
        } else {
            None
        };
        match reason {
            Some(reason) => plan.skipped.push(SkippedAttachment {
                name: attachment.name.clone(),
                mime: attachment.mime.clone(),
                reason,
            }),
            None => {
                total += size;
                plan.take.push(index);
            }
        }
    }
    plan
}

/// `mail`'s attachments stored as blobs (`BlobToolkit::put_bytes`, then `promote`), as
/// [`plan_attachments`] plans them. One the store refuses is named as skipped.
pub fn store_attachments(
    blob: &BlobToolkit,
    mail: &ParsedMail,
    bounds: &IoTextBlobConfig,
) -> StoredAttachments {
    let plan = plan_attachments(mail, bounds);
    let mut stored = StoredAttachments {
        blobs: Vec::with_capacity(plan.take.len()),
        skipped: plan.skipped,
        inline_skipped: plan.inline_skipped,
    };
    for index in plan.take {
        let attachment = &mail.attachments[index];
        let result = blob
            .put_bytes(&attachment.bytes, &attachment.name, &attachment.mime)
            .and_then(|blob_ref| blob.promote(&blob_ref).map(|()| blob_ref));
        match result {
            Ok(blob_ref) => stored.blobs.push(blob_ref),
            Err(error) => stored.skipped.push(SkippedAttachment {
                name: attachment.name.clone(),
                mime: attachment.mime.clone(),
                reason: SkipReason::NotStored {
                    error: error.to_string(),
                },
            }),
        }
    }
    stored
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_mail;
    use crate::parse::tests::mail_with_attachments;

    #[test]
    fn a_pdf_is_taken_a_docx_named_and_an_inline_image_skipped_silently() {
        let parsed = parse_mail(&mail_with_attachments()).unwrap();
        let plan = plan_attachments(&parsed, &IoTextBlobConfig::default());
        let taken: Vec<&str> = plan
            .take
            .iter()
            .map(|index| parsed.attachments[*index].name.as_str())
            .collect();
        assert_eq!(taken, vec!["invoice.pdf", "scan.pdf"]);
        assert_eq!(plan.inline_skipped, 1, "the logo");
        assert_eq!(plan.skipped.len(), 1);
        assert_eq!(
            plan.skipped[0].line(),
            "[attachment skipped: contract.docx \
             (application/vnd.openxmlformats-officedocument.wordprocessingml.document)]"
        );
    }

    fn attachment(name: &str, mime: &str, size: usize) -> MailAttachment {
        MailAttachment {
            name: name.to_string(),
            mime: mime.to_string(),
            bytes: vec![b'x'; size],
            inline: false,
            content_id: None,
        }
    }

    #[test]
    fn the_bounds_are_text_v1s_count_size_and_total() {
        let mut parsed = parse_mail(&mail_with_attachments()).unwrap();
        let bounds = IoTextBlobConfig {
            max_attachments: 2,
            max_attachment_bytes: 10,
            max_total_attachment_bytes: 15,
            ..IoTextBlobConfig::default()
        };
        parsed.attachments = vec![
            attachment("a.pdf", "application/pdf", 8),
            attachment("big.pdf", "application/pdf", 11),
            attachment("b.png", "image/png", 8),
            attachment("c.txt", "text/plain", 2),
            attachment("d.txt", "text/plain", 2),
        ];
        let plan = plan_attachments(&parsed, &bounds);
        assert_eq!(plan.take, vec![0, 3]);
        let reasons: Vec<(&str, &SkipReason)> = plan
            .skipped
            .iter()
            .map(|skipped| (skipped.name.as_str(), &skipped.reason))
            .collect();
        assert_eq!(
            reasons,
            vec![
                ("big.pdf", &SkipReason::TooLarge { max_bytes: 10 }),
                ("b.png", &SkipReason::OverTotal { max_bytes: 15 }),
                ("d.txt", &SkipReason::TooMany { max: 2 }),
            ]
        );
        assert_eq!(
            SkippedAttachment {
                name: "scan.pdf".to_string(),
                mime: "application/pdf".to_string(),
                reason: SkipReason::TooLarge {
                    max_bytes: 20 * 1024 * 1024
                },
            }
            .line(),
            "[attachment skipped: scan.pdf (application/pdf): larger than 20 MiB]"
        );
    }

    #[test]
    fn stored_attachments_become_blobs() {
        let root = std::env::temp_dir().join(format!("io-mail-blobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let blob = BlobToolkit::new(fluxbee_sdk::blob::BlobConfig {
            blob_root: root.clone(),
            name_max_chars: fluxbee_sdk::blob::BLOB_NAME_MAX_CHARS,
            max_blob_bytes: None,
        })
        .unwrap();
        let parsed = parse_mail(&mail_with_attachments()).unwrap();
        let stored = store_attachments(&blob, &parsed, &IoTextBlobConfig::default());
        let _ = std::fs::remove_dir_all(&root);
        let names: Vec<(&str, &str)> = stored
            .blobs
            .iter()
            .map(|blob_ref| (blob_ref.filename_original.as_str(), blob_ref.mime.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("invoice.pdf", "application/pdf"),
                ("scan.pdf", "application/pdf")
            ]
        );
        assert_eq!(stored.inputs().len(), 2);
        assert_eq!(stored.skipped.len(), 1);
        assert_eq!(stored.inline_skipped, 1);
    }
}
