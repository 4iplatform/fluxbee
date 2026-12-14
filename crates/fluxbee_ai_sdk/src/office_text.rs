//! An Office file as the model reads it (FINDINGS A-504): a Word document's paragraphs and tables,
//! an Excel workbook's sheets as CSV. People send these more than any other file, and no AI provider
//! takes them as they are (Anthropic takes only PDF): their text goes, to an agent with `multimodal`
//! off too. They are known by their bytes, whatever type the mail program gives them. An old binary
//! Office file, or one with a password, is not read, and the model is told why, to ask for another
//! form. PowerPoint and LibreOffice's files are not read yet.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::ops::ControlFlow;

use chrono::{Datelike, Days, NaiveDate};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use zip::result::ZipError;
use zip::ZipArchive;

/// The most an Office file may unpack to, all its parts read: a zip of a few MB can unpack to
/// gigabytes.
const MAX_UNPACKED_BYTES: u64 = 50 * 1024 * 1024;
/// The first bytes of an OLE2 file: Office 97-2003's binary files, and a .docx or .xlsx with a
/// password, which Office keeps encrypted in one.
const OLE2_MAGIC: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
/// The first bytes of a zip, which a .docx and a .xlsx are.
const ZIP_MAGIC: [u8; 4] = *b"PK\x03\x04";
/// The stream an OLE2 file with a password keeps its document in.
const ENCRYPTED_PACKAGE: &str = "EncryptedPackage";
const WORD: &str = "Word document";
const EXCEL: &str = "Excel workbook";
/// The part that holds a Word document's body.
const WORD_BODY: &str = "word/document.xml";
/// The part that lists an Excel workbook's sheets, and its relationships.
const WORKBOOK: &str = "xl/workbook.xml";
const WORKBOOK_RELS: &str = "xl/_rels/workbook.xml.rels";
/// The most columns a sheet has, XFD's.
const MAX_COLUMNS: usize = 16_384;

/// What the model gets of an Office file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OfficeRead {
    /// The text of this `kind` of file: whole, or cut with a last line that says so.
    Text { kind: &'static str, text: String },
    /// Nothing, for this reason.
    NotRead(String),
}

/// What the model gets of `data` when its bytes are an Office file's, None when they are not: the
/// text of a Word document or an Excel workbook, cut at `max_chars` characters with a last line that
/// says so; or why it is not read.
pub(crate) fn office_text(data: &[u8], max_chars: usize) -> Option<OfficeRead> {
    office_text_within(data, max_chars, MAX_UNPACKED_BYTES)
}

/// `office_text`, unpacking `max_unpacked` bytes at most.
fn office_text_within(data: &[u8], max_chars: usize, max_unpacked: u64) -> Option<OfficeRead> {
    if data.starts_with(&OLE2_MAGIC) {
        let reason = if holds_utf16(data, ENCRYPTED_PACKAGE) {
            "it is protected with a password, which is not read: ask for it without one, or as a PDF"
        } else {
            "it is a file in Microsoft's old binary form (Office 97-2003: .doc, .xls, .ppt, or \
             Outlook's .msg), which is not read: ask for it as .docx or .xlsx, or as a PDF"
        };
        return Some(OfficeRead::NotRead(reason.to_string()));
    }
    if !data.starts_with(&ZIP_MAGIC) {
        return None;
    }
    // The zip and its XML come from whoever wrote the mail: a reader that panics on a file made to
    // break it fails that file, never the turn.
    std::panic::catch_unwind(|| read_package(data, max_chars, max_unpacked)).unwrap_or_else(|_| {
        tracing::warn!("an Office file's reader panicked; the file is not given to the model");
        Some(OfficeRead::NotRead(
            "it looks like an Office file but could not be read: ask for it again, or as a PDF"
                .to_string(),
        ))
    })
}

/// What a zip gives the model when it is a Word document or an Excel workbook, None when it is
/// neither.
fn read_package(data: &[u8], max_chars: usize, max_unpacked: u64) -> Option<OfficeRead> {
    let mut package = Package {
        zip: ZipArchive::new(Cursor::new(data)).ok()?,
        left: max_unpacked,
    };
    let kind = if package.has(WORD_BODY) {
        WORD
    } else if package.has(WORKBOOK) {
        EXCEL
    } else {
        return None;
    };
    let mut out = Out::new(max_chars);
    let read = if kind == WORD {
        word_text(&mut package, &mut out)
    } else {
        excel_text(&mut package, &mut out)
    };
    Some(match read {
        Ok(()) => OfficeRead::Text {
            kind,
            text: out.finish(kind),
        },
        Err(Unread::TooLarge) => OfficeRead::NotRead(format!(
            "its contents are over {} MB unpacked, the most a document may have",
            max_unpacked / (1024 * 1024)
        )),
        Err(Unread::Broken) => OfficeRead::NotRead(format!(
            "it looks like a {kind} but could not be read: ask for it again, or as a PDF"
        )),
    })
}

/// The text of an Office file of this `kind` as the model reads it: whole, or cut at `max_chars`
/// characters with a last line that says so. The file's blob is the file, not this text: the line
/// gives no offset to read on from.
pub(crate) fn cut_text(text: &str, max_chars: usize, kind: &str) -> String {
    match text.char_indices().nth(max_chars) {
        None => text.to_string(),
        Some((cut, _)) => format!(
            "{}\n[cut at {max_chars} characters of the {kind}'s text]",
            &text[..cut]
        ),
    }
}

/// Why an Office file is not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unread {
    /// Its parts unpack to more than the most a document may have.
    TooLarge,
    /// Its zip or its XML is not what Word or Excel writes.
    Broken,
}

/// The zip of an Office file, whose parts are read with what all of them may still unpack to.
struct Package<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    /// Bytes still to unpack.
    left: u64,
}

impl Package<'_> {
    fn has(&self, part: &str) -> bool {
        self.zip.file_names().any(|name| name == part)
    }

    /// Walks the XML of `part`, the elements named in `skip` left out with all they hold, until
    /// `visit` breaks or the part ends. False when the file has no such part.
    fn walk(
        &mut self,
        part: &str,
        skip: &[&str],
        mut visit: impl FnMut(Xml<'_>) -> ControlFlow<()>,
    ) -> Result<bool, Unread> {
        let file = match self.zip.by_name(part) {
            Ok(file) => file,
            Err(ZipError::FileNotFound) => return Ok(false),
            Err(_) => return Err(Unread::Broken),
        };
        let mut reader = Reader::from_reader(BufReader::new(Counted {
            inner: file,
            left: self.left,
            over: false,
        }));
        let walked = walk_xml(&mut reader, skip, &mut visit);
        let counted = reader.into_inner().into_inner();
        self.left = counted.left;
        if counted.over {
            return Err(Unread::TooLarge);
        }
        walked.map(|()| true)
    }
}

/// A part's bytes as they unpack, counted against what the file may still unpack.
struct Counted<R> {
    inner: R,
    left: u64,
    /// Whether the part went past it.
    over: bool,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        match self.left.checked_sub(read as u64) {
            Some(left) => {
                self.left = left;
                Ok(read)
            }
            None => {
                self.over = true;
                Err(std::io::Error::other(
                    "past the most an Office file may unpack to",
                ))
            }
        }
    }
}

/// What `Package::walk` gives its visitor.
enum Xml<'e> {
    /// An element opened: its local name, and the element, for its attributes (`attr`).
    Open(&'e str, &'e BytesStart<'e>),
    /// An element closed, by its local name.
    Close(&'e str),
    /// Text, its references resolved.
    Text(&'e str),
}

/// Reads `reader`'s events into `visit`, as `Package::walk` says.
fn walk_xml<R: BufRead>(
    reader: &mut Reader<R>,
    skip: &[&str],
    visit: &mut impl FnMut(Xml<'_>) -> ControlFlow<()>,
) -> Result<(), Unread> {
    let mut buf = Vec::new();
    // How deep in a left-out element the reader is: 0 out of any.
    let mut skipped = 0usize;
    loop {
        buf.clear();
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|_| Unread::Broken)?;
        let flow = match &event {
            Event::Eof => return Ok(()),
            Event::Start(element) => {
                let name = element.local_name();
                if skipped > 0 || skip.contains(&name.as_ref()) {
                    skipped += 1;
                    continue;
                }
                visit(Xml::Open(name.as_ref(), element))
            }
            Event::End(_) if skipped > 0 => {
                skipped -= 1;
                continue;
            }
            _ if skipped > 0 => continue,
            Event::End(element) => visit(Xml::Close(element.local_name().as_ref())),
            Event::Empty(element) => {
                let name = element.local_name();
                if skip.contains(&name.as_ref()) {
                    continue;
                }
                match visit(Xml::Open(name.as_ref(), element)) {
                    ControlFlow::Continue(()) => visit(Xml::Close(name.as_ref())),
                    flow => flow,
                }
            }
            Event::Text(text) => visit(Xml::Text(&text.xml10_content())),
            Event::CData(text) => visit(Xml::Text(&text.xml10_content())),
            Event::GeneralRef(reference) => {
                let mut utf8 = [0; 4];
                let text = match reference.resolve_char_ref() {
                    Ok(Some(ch)) => Some(&*ch.encode_utf8(&mut utf8)),
                    Ok(None) => quick_xml::escape::resolve_predefined_entity(reference),
                    Err(_) => None,
                };
                match text {
                    Some(text) => visit(Xml::Text(text)),
                    None => continue,
                }
            }
            _ => continue,
        };
        if flow.is_break() {
            return Ok(());
        }
    }
}

/// The value of `element`'s attribute whose local name is `name`, its references resolved.
fn attr(element: &BytesStart<'_>, name: &str) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| attribute.key.local_name().as_ref() == name)
        .and_then(|attribute| {
            attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(Cow::into_owned)
        })
}

/// Whether `data` holds `name` as OLE2 writes a stream's name, in UTF-16LE.
fn holds_utf16(data: &[u8], name: &str) -> bool {
    let name = name
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<u8>>();
    data.windows(name.len())
        .any(|window| window == name.as_slice())
}

/// The text an Office file gives, a line at a time, until it is over `limit` characters.
struct Out {
    text: String,
    chars: usize,
    limit: usize,
    /// Whether a blank line is owed before the next line.
    blank: bool,
}

impl Out {
    fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            chars: 0,
            limit,
            blank: false,
        }
    }

    /// Writes `line` without the spaces at its end. A blank one is only owed, and written before the
    /// next line that is not, so the text never starts with a blank line nor has two together.
    /// Breaks once the text is over its limit.
    fn line(&mut self, line: &str) -> ControlFlow<()> {
        let line = line.trim_end();
        if line.trim_start().is_empty() {
            self.blank = !self.text.is_empty();
        } else {
            if !self.text.is_empty() {
                let gap = if std::mem::take(&mut self.blank) {
                    "\n\n"
                } else {
                    "\n"
                };
                self.push(gap);
            }
            self.push(line);
        }
        if self.full() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn push(&mut self, text: &str) {
        self.text.push_str(text);
        self.chars += text.chars().count();
    }

    /// Whether the text is over its limit, and the file is read no further.
    fn full(&self) -> bool {
        self.chars > self.limit
    }

    /// The text as the model reads it, cut at its limit with a line that says so.
    fn finish(self, kind: &str) -> String {
        if self.text.is_empty() {
            return "[it holds no text]".to_string();
        }
        cut_text(&self.text, self.limit, kind)
    }
}

// --- Word ---

/// A Word document's body: its paragraphs, a line each, and its tables, a line for each row with its
/// cells between ` | `. Tracked insertions are in, deletions out; text boxes are in, once. Headers,
/// footers, footnotes and comments are parts of their own, not read; images have no text.
fn word_text(package: &mut Package<'_>, out: &mut Out) -> Result<(), Unread> {
    let mut body = WordBody::default();
    // Deleted and moved-away text, and the copy of a text box kept for programs that cannot read
    // the first.
    package.walk(WORD_BODY, &["del", "moveFrom", "Fallback"], |xml| {
        body.read(xml, out)
    })?;
    let _ = out.line(&body.line);
    Ok(())
}

/// A Word document's body as it is read.
#[derive(Default)]
struct WordBody {
    /// The paragraph being read, when it is in no table.
    line: String,
    /// The tables being read, the innermost last.
    tables: Vec<WordTable>,
    /// How deep in runs (`w:r`), where a tab or a break is text.
    runs: usize,
    /// How deep in text (`w:t`).
    texts: usize,
}

/// A table being read: the cells of its row so far, and the cell being read.
#[derive(Default)]
struct WordTable {
    row: Vec<String>,
    cell: Option<String>,
}

impl WordBody {
    fn read(&mut self, xml: Xml<'_>, out: &mut Out) -> ControlFlow<()> {
        match xml {
            Xml::Open(name, _) => match name {
                "r" => self.runs += 1,
                "t" => self.texts += 1,
                "tab" if self.runs > 0 => self.push("\t"),
                "br" | "cr" if self.runs > 0 => {
                    let gap = if self.in_cell() { " " } else { "\n" };
                    self.push(gap);
                }
                "noBreakHyphen" if self.runs > 0 => self.push("-"),
                "tbl" => {
                    if self.tables.is_empty() {
                        // A blank line before a table, and after it.
                        let _ = out.line("");
                    }
                    self.tables.push(WordTable::default());
                }
                "tc" => {
                    if let Some(table) = self.tables.last_mut() {
                        table.cell = Some(String::new());
                    }
                }
                _ => {}
            },
            Xml::Close(name) => match name {
                "r" => self.runs = self.runs.saturating_sub(1),
                "t" => self.texts = self.texts.saturating_sub(1),
                "p" => return self.end_paragraph(out),
                "tc" => {
                    if let Some(table) = self.tables.last_mut() {
                        let cell = table.cell.take().unwrap_or_default();
                        table
                            .row
                            .push(cell.split_whitespace().collect::<Vec<_>>().join(" "));
                    }
                }
                "tr" => return self.end_row(out),
                "tbl" => {
                    self.tables.pop();
                    if self.tables.is_empty() {
                        return out.line("");
                    }
                }
                _ => {}
            },
            Xml::Text(text) => {
                if self.texts > 0 {
                    self.push(text);
                }
            }
        }
        ControlFlow::Continue(())
    }

    /// A paragraph ends: a line of its own, or a space in the cell it is in.
    fn end_paragraph(&mut self, out: &mut Out) -> ControlFlow<()> {
        if self.in_cell() {
            self.push(" ");
            return ControlFlow::Continue(());
        }
        let line = std::mem::take(&mut self.line);
        out.line(&line)
    }

    /// A row ends: a line with its cells between ` | `; in a table inside a cell, text of that cell,
    /// its cells between ` / ` and its rows between `; `. A row with no text is no line.
    fn end_row(&mut self, out: &mut Out) -> ControlFlow<()> {
        let Some(table) = self.tables.last_mut() else {
            return ControlFlow::Continue(());
        };
        let cells = std::mem::take(&mut table.row);
        if cells.iter().all(String::is_empty) {
            return ControlFlow::Continue(());
        }
        let depth = self.tables.len();
        if depth == 1 {
            return out.line(&cells.join(" | "));
        }
        if let Some(cell) = self.tables[depth - 2].cell.as_mut() {
            cell.truncate(cell.trim_end().len());
            if !cell.is_empty() {
                cell.push_str("; ");
            }
            cell.push_str(&cells.join(" / "));
        }
        ControlFlow::Continue(())
    }

    /// Text of the cell being read, or of the paragraph.
    fn push(&mut self, text: &str) {
        match self.tables.last_mut().and_then(|table| table.cell.as_mut()) {
            Some(cell) => cell.push_str(text),
            None => self.line.push_str(text),
        }
    }

    fn in_cell(&self) -> bool {
        self.tables.last().is_some_and(|table| table.cell.is_some())
    }
}

// --- Excel ---

/// An Excel workbook's sheets in its order, each a line that names it and its rows as CSV. A formula
/// gives the value Excel saved with it; a date or a time, as ISO writes it; a percentage, with its
/// sign; a number, to the 15 digits Excel keeps.
fn excel_text(package: &mut Package<'_>, out: &mut Out) -> Result<(), Unread> {
    let book = workbook(package)?;
    let rels = relationships(package, WORKBOOK_RELS, "xl")?;
    let strings = match rels
        .values()
        .find(|rel| rel.kind.ends_with("/sharedStrings"))
    {
        Some(rel) => shared_strings(package, &rel.target)?,
        None => Vec::new(),
    };
    let styles = match rels.values().find(|rel| rel.kind.ends_with("/styles")) {
        Some(rel) => cell_styles(package, &rel.target)?,
        None => Vec::new(),
    };
    for (index, sheet) in book.sheets.iter().enumerate() {
        if index > 0 {
            let _ = out.line("");
        }
        let hidden = if sheet.hidden { " (hidden)" } else { "" };
        if out
            .line(&format!("Sheet: {}{hidden}", sheet.name))
            .is_break()
        {
            return Ok(());
        }
        let rel = rels.get(&sheet.rel).ok_or(Unread::Broken)?;
        if !rel.kind.ends_with("/worksheet") {
            let what = if rel.kind.ends_with("/chartsheet") {
                "[a chart, not a sheet of cells: not read]"
            } else {
                "[not a sheet of cells: not read]"
            };
            if out.line(what).is_break() {
                return Ok(());
            }
            continue;
        }
        let mut rows = SheetRows {
            strings: &strings,
            styles: &styles,
            date1904: book.date1904,
            row: Vec::new(),
            column: 0,
            cell: None,
            in_value: false,
            written: 0,
        };
        if !package.walk(&rel.target, &["rPh"], |xml| rows.read(xml, out))? {
            return Err(Unread::Broken);
        }
        if out.full() {
            return Ok(());
        }
        if rows.written == 0 && out.line("[empty]").is_break() {
            return Ok(());
        }
    }
    Ok(())
}

/// A workbook's sheets, in its order, and whether its dates count from 1904.
struct Workbook {
    sheets: Vec<Sheet>,
    date1904: bool,
}

/// A sheet as the workbook lists it: its name, its relationship's id, and whether it is hidden.
struct Sheet {
    name: String,
    rel: String,
    hidden: bool,
}

fn workbook(package: &mut Package<'_>) -> Result<Workbook, Unread> {
    let mut book = Workbook {
        sheets: Vec::new(),
        date1904: false,
    };
    package.walk(WORKBOOK, &[], |xml| {
        match xml {
            Xml::Open("workbookPr", element) => {
                book.date1904 =
                    attr(element, "date1904").is_some_and(|on| on == "1" || on == "true");
            }
            Xml::Open("sheet", element) => {
                if let (Some(name), Some(rel)) = (attr(element, "name"), attr(element, "id")) {
                    let hidden = attr(element, "state").is_some_and(|state| state != "visible");
                    book.sheets.push(Sheet { name, rel, hidden });
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    })?;
    Ok(book)
}

/// A relationship of a part: its type, and the part it points to.
struct Rel {
    kind: String,
    target: String,
}

/// The relationships in `part`, by id, their targets read from the folder `base`. Those that point
/// out of the file are left out.
fn relationships(
    package: &mut Package<'_>,
    part: &str,
    base: &str,
) -> Result<HashMap<String, Rel>, Unread> {
    let mut rels = HashMap::new();
    let found = package.walk(part, &[], |xml| {
        if let Xml::Open("Relationship", element) = xml {
            if attr(element, "TargetMode").as_deref() != Some("External") {
                if let (Some(id), Some(kind), Some(target)) = (
                    attr(element, "Id"),
                    attr(element, "Type"),
                    attr(element, "Target"),
                ) {
                    let target = part_path(base, &target);
                    rels.insert(id, Rel { kind, target });
                }
            }
        }
        ControlFlow::Continue(())
    })?;
    if !found {
        return Err(Unread::Broken);
    }
    Ok(rels)
}

/// The part a relationship's `target` points to, from the folder `base`: `worksheets/sheet1.xml`
/// from `xl` is `xl/worksheets/sheet1.xml`; a target that starts with `/` is from the file's root.
fn part_path(base: &str, target: &str) -> String {
    let mut path = if target.starts_with('/') {
        Vec::new()
    } else {
        base.split('/')
            .filter(|segment| !segment.is_empty())
            .collect::<Vec<_>>()
    };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            segment => path.push(segment),
        }
    }
    path.join("/")
}

/// The workbook's shared strings, in order: a cell of type `s` holds an index in them. A string's
/// text is all its runs', without its phonetic guide (`rPh`).
fn shared_strings(package: &mut Package<'_>, part: &str) -> Result<Vec<String>, Unread> {
    let mut strings = Vec::new();
    let mut current: Option<String> = None;
    let mut texts = 0usize;
    let found = package.walk(part, &["rPh"], |xml| {
        match xml {
            Xml::Open("si", _) => current = Some(String::new()),
            Xml::Open("t", _) => texts += 1,
            Xml::Close("t") => texts = texts.saturating_sub(1),
            Xml::Close("si") => {
                strings.extend(current.take().map(|text| unescaped(&text).into_owned()));
            }
            Xml::Text(text) if texts > 0 => {
                if let Some(current) = current.as_mut() {
                    current.push_str(text);
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    })?;
    if !found {
        return Err(Unread::Broken);
    }
    Ok(strings)
}

/// A string as Excel writes it, with the characters XML cannot hold as `_xHHHH_` (a line break as
/// `_x000A_`), and `_x005F_` for a `_` that would read as one.
fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains("_x") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        out.push_str(&rest[..at]);
        let escaped = rest[at..]
            .get(..7)
            .filter(|escape| escape.ends_with('_'))
            .and_then(|escape| escape.get(2..6))
            .filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .and_then(char::from_u32);
        match escaped {
            Some(ch) => {
                out.push(ch);
                rest = &rest[at + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[at + 2..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// What a cell's format shows its number as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Number,
    Percent,
    Date,
    Time,
    DateTime,
    /// Time elapsed, its hours past a day kept (`[h]:mm:ss`).
    Duration,
}

/// What each cell style shows a number as, by its place in `cellXfs` (a cell's `s`).
fn cell_styles(package: &mut Package<'_>, part: &str) -> Result<Vec<Shown>, Unread> {
    let mut codes = HashMap::<u32, String>::new();
    let mut formats = Vec::<u32>::new();
    let (mut in_codes, mut in_cells) = (false, false);
    let found = package.walk(part, &[], |xml| {
        match xml {
            Xml::Open("numFmts", _) => in_codes = true,
            Xml::Close("numFmts") => in_codes = false,
            Xml::Open("cellXfs", _) => in_cells = true,
            Xml::Close("cellXfs") => in_cells = false,
            Xml::Open("numFmt", element) if in_codes => {
                if let (Some(id), Some(code)) = (
                    attr(element, "numFmtId").and_then(|id| id.parse().ok()),
                    attr(element, "formatCode"),
                ) {
                    codes.insert(id, code);
                }
            }
            Xml::Open("xf", element) if in_cells => formats.push(
                attr(element, "numFmtId")
                    .and_then(|id| id.parse().ok())
                    .unwrap_or(0),
            ),
            _ => {}
        }
        ControlFlow::Continue(())
    })?;
    if !found {
        return Err(Unread::Broken);
    }
    Ok(formats
        .into_iter()
        .map(|id| shown_as(id, codes.get(&id).map(String::as_str)))
        .collect())
}

/// What the number format `id` shows a number as: by its `code` when the file writes one, else as
/// Excel's built-in format of that id.
fn shown_as(id: u32, code: Option<&str>) -> Shown {
    if let Some(code) = code {
        return shown_by_code(code);
    }
    match id {
        9 | 10 => Shown::Percent,
        14..=17 | 27..=36 | 50..=58 => Shown::Date,
        18..=21 | 45 | 47 => Shown::Time,
        22 => Shown::DateTime,
        46 => Shown::Duration,
        _ => Shown::Number,
    }
}

/// What a number format shows a number as, by its first section, the one for numbers from zero up:
/// a date when it writes a year, a day or a month (an `m` with no hour or second near it; beside one,
/// a minute), a time when it writes an hour or a second, time elapsed with `[h]`, `[m]` or `[s]`, a
/// percentage with `%`. Quoted text, escaped characters and the other brackets (a color, a
/// condition, a locale) write none of them.
fn shown_by_code(code: &str) -> Shown {
    let mut letters = String::new();
    let (mut elapsed, mut percent) = (false, false);
    let mut chars = code.chars();
    while let Some(ch) = chars.next() {
        match ch {
            ';' => break,
            '"' => {
                for quoted in chars.by_ref() {
                    if quoted == '"' {
                        break;
                    }
                }
            }
            // An escaped character, a space as wide as one, or one that fills the cell.
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                let bracket = chars
                    .by_ref()
                    .take_while(|&ch| ch != ']')
                    .collect::<String>()
                    .to_ascii_lowercase();
                elapsed |= matches!(bracket.as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss");
            }
            '%' => percent = true,
            ch => letters.push(ch.to_ascii_lowercase()),
        }
    }
    if elapsed {
        return Shown::Duration;
    }
    let letters = letters.replace("am/pm", "").replace("a/p", "");
    let has = |letter: char| letters.contains(letter);
    let time = has('h') || has('s');
    let date = has('y') || has('d') || (has('m') && !time);
    match (date, time) {
        (true, true) => Shown::DateTime,
        (true, false) => Shown::Date,
        (false, true) => Shown::Time,
        (false, false) if percent => Shown::Percent,
        (false, false) => Shown::Number,
    }
}

/// A cell's number as Excel shows it with a format that shows `shown`; its number when it is no date
/// Excel writes, and `raw` when it is no number.
fn shown_number(raw: &str, shown: Shown, date1904: bool) -> String {
    let Some(value) = raw
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
    else {
        return raw.to_string();
    };
    let text = match shown {
        Shown::Number => None,
        Shown::Percent => Some(format!("{}%", number(value * 100.0))),
        Shown::Date | Shown::Time | Shown::DateTime => serial_text(value, shown, date1904),
        Shown::Duration => duration(value),
    };
    text.unwrap_or_else(|| number(value))
}

/// A number to the 15 significant digits Excel keeps: plain, or with an exponent from 1e15 up and
/// under 1e-9, as Excel's General shows such numbers.
fn number(value: f64) -> String {
    let kept = format!("{value:.14e}").parse::<f64>().unwrap_or(value);
    let size = kept.abs();
    if size == 0.0 {
        "0".to_string()
    } else if (1e-9..1e15).contains(&size) {
        kept.to_string()
    } else {
        format!("{kept:e}")
    }
}

/// An Excel date serial as ISO writes it: the date, `YYYY-MM-DD`; the time, `HH:MM` (`HH:MM:SS`
/// with seconds); or both. Its days count from 1899-12-31, and past the 1900-02-29 that Excel counts
/// and that never was, from 1899-12-30; in a workbook that says so, from 1904-01-01. None for a date
/// Excel does not write.
fn serial_text(serial: f64, shown: Shown, date1904: bool) -> Option<String> {
    if !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    // To the second, as Excel shows it.
    let seconds = (serial * 86_400.0).round() as u64;
    let (days, second) = (seconds / 86_400, seconds % 86_400);
    let time = match (second / 3_600, second % 3_600 / 60, second % 60) {
        (hour, minute, 0) => format!("{hour:02}:{minute:02}"),
        (hour, minute, second) => format!("{hour:02}:{minute:02}:{second:02}"),
    };
    if shown == Shown::Time {
        return Some(time);
    }
    let date = match (date1904, days) {
        (true, days) => iso_date(1904, 1, 1, days)?,
        (false, 0) if shown == Shown::DateTime => return Some(time),
        (false, 0) => return None,
        (false, 60) => "1900-02-29".to_string(),
        (false, days @ 1..=59) => iso_date(1899, 12, 31, days)?,
        (false, days) => iso_date(1899, 12, 30, days)?,
    };
    Some(match shown {
        Shown::DateTime => format!("{date} {time}"),
        _ => date,
    })
}

/// The day `days` after `year-month-day`, as ISO writes it.
fn iso_date(year: i32, month: u32, day: u32, days: u64) -> Option<String> {
    let date = NaiveDate::from_ymd_opt(year, month, day)?.checked_add_days(Days::new(days))?;
    Some(format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        date.month(),
        date.day()
    ))
}

/// Time elapsed as `[h]:mm:ss` shows it, its hours past a day kept.
fn duration(serial: f64) -> Option<String> {
    if serial < 0.0 {
        return None;
    }
    let seconds = (serial * 86_400.0).round() as u64;
    Some(format!(
        "{}:{:02}:{:02}",
        seconds / 3_600,
        seconds % 3_600 / 60,
        seconds % 60
    ))
}

/// A sheet's rows, read into CSV lines a cell at a time.
struct SheetRows<'w> {
    strings: &'w [String],
    styles: &'w [Shown],
    date1904: bool,
    /// The fields of the row being read, by column: those with nothing at its end are not there.
    row: Vec<String>,
    /// The column of the cell read last in the row.
    column: usize,
    /// The cell being read.
    cell: Option<SheetCell>,
    /// Whether its value's text is being read: in `v`, or in a `t` of an inline string.
    in_value: bool,
    /// Rows written.
    written: usize,
}

/// A cell being read: its column, its type (`t`), its style (`s`) and its value's text.
struct SheetCell {
    column: usize,
    kind: String,
    style: usize,
    value: String,
}

impl SheetRows<'_> {
    fn read(&mut self, xml: Xml<'_>, out: &mut Out) -> ControlFlow<()> {
        match xml {
            Xml::Open("row", _) => {
                self.row.clear();
                self.column = 0;
            }
            Xml::Open("c", element) => {
                let column = attr(element, "r")
                    .and_then(|reference| column_of(&reference))
                    .unwrap_or(self.column + 1);
                self.column = column;
                self.cell = (column <= MAX_COLUMNS).then(|| SheetCell {
                    column,
                    kind: attr(element, "t").unwrap_or_default(),
                    style: attr(element, "s")
                        .and_then(|style| style.parse().ok())
                        .unwrap_or(0),
                    value: String::new(),
                });
            }
            Xml::Open("v" | "t", _) if self.cell.is_some() => self.in_value = true,
            Xml::Close("v" | "t") => self.in_value = false,
            Xml::Text(text) if self.in_value => {
                if let Some(cell) = self.cell.as_mut() {
                    cell.value.push_str(text);
                }
            }
            Xml::Close("c") => {
                if let Some(cell) = self.cell.take() {
                    let value = self.value(&cell);
                    if !value.is_empty() {
                        if self.row.len() < cell.column {
                            self.row.resize(cell.column, String::new());
                        }
                        self.row[cell.column - 1] = value;
                    }
                }
            }
            Xml::Close("row") => return self.end_row(out),
            _ => {}
        }
        ControlFlow::Continue(())
    }

    /// A cell's value as Excel shows it.
    fn value(&self, cell: &SheetCell) -> String {
        let value = cell.value.as_str();
        match cell.kind.as_str() {
            "s" => value
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|index| self.strings.get(index))
                .cloned()
                .unwrap_or_default(),
            "inlineStr" | "str" => unescaped(value).into_owned(),
            "b" => match value.trim() {
                "1" => "TRUE".to_string(),
                "0" => "FALSE".to_string(),
                other => other.to_string(),
            },
            "e" | "d" => value.to_string(),
            _ if value.trim().is_empty() => String::new(),
            _ => {
                let shown = self
                    .styles
                    .get(cell.style)
                    .copied()
                    .unwrap_or(Shown::Number);
                shown_number(value, shown, self.date1904)
            }
        }
    }

    /// A row ends: a CSV line of its fields, none for a row with nothing.
    fn end_row(&mut self, out: &mut Out) -> ControlFlow<()> {
        let fields = std::mem::take(&mut self.row);
        if fields.is_empty() {
            return ControlFlow::Continue(());
        }
        self.written += 1;
        let line = fields
            .iter()
            .map(String::as_str)
            .map(csv_field)
            .collect::<Vec<_>>()
            .join(",");
        out.line(&line)
    }
}

/// The column of a cell reference such as `B3`, 1 for A; past XFD, one past the last.
fn column_of(reference: &str) -> Option<usize> {
    let mut column = 0usize;
    for letter in reference.bytes().take_while(u8::is_ascii_alphabetic) {
        column = (column * 26 + usize::from(letter.to_ascii_uppercase() - b'A') + 1)
            .min(MAX_COLUMNS + 1);
    }
    (column > 0).then_some(column)
}

/// A CSV field: in quotes when it holds a comma, a quote or a line break, or starts or ends with a
/// space, each quote in it doubled.
fn csv_field(field: &str) -> Cow<'_, str> {
    let quoted = field.contains(|ch: char| matches!(ch, ',' | '"' | '\n' | '\r'))
        || field.starts_with(' ')
        || field.ends_with(' ');
    if quoted {
        Cow::Owned(format!("\"{}\"", field.replace('"', "\"\"")))
    } else {
        Cow::Borrowed(field)
    }
}

/// Office files made in memory, for the tests here and text_payload's.
#[cfg(test)]
pub(crate) mod test_files {
    use std::io::{Cursor, Write};

    /// A zip of `parts`, each its name and its text, compressed as Office does.
    pub(crate) fn package(parts: &[(&str, &str)]) -> Vec<u8> {
        packed(parts, zip::CompressionMethod::Deflated)
    }

    /// A zip of `parts`, each its name and its text, compressed with `method`.
    pub(crate) fn packed(parts: &[(&str, &str)], method: zip::CompressionMethod) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in parts {
            let options = zip::write::FileOptions::default().compression_method(method);
            zip.start_file(*name, options).expect("a part");
            zip.write_all(text.as_bytes()).expect("its text");
        }
        zip.finish().expect("the zip").into_inner()
    }

    /// A .docx whose body is `body`, WordprocessingML with the prefix `w`.
    pub(crate) fn docx(body: &str) -> Vec<u8> {
        let document = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
             <w:body>{body}</w:body></w:document>"
        );
        package(&[("word/document.xml", document.as_str())])
    }

    /// An old .xls: OLE2's first bytes, and a directory with no encrypted package.
    pub(crate) fn old_xls() -> Vec<u8> {
        let mut data = super::OLE2_MAGIC.to_vec();
        data.extend("Workbook".encode_utf16().flat_map(u16::to_le_bytes));
        data.resize(1024, 0);
        data
    }
}

#[cfg(test)]
mod tests {
    use super::test_files::{docx, old_xls, package, packed};
    use super::*;

    fn text_of(data: &[u8], max_chars: usize) -> (&'static str, String) {
        match office_text(data, max_chars) {
            Some(OfficeRead::Text { kind, text }) => (kind, text),
            other => panic!("not text: {other:?}"),
        }
    }

    fn not_read(data: &[u8]) -> String {
        match office_text(data, 1_000) {
            Some(OfficeRead::NotRead(reason)) => reason,
            other => panic!("read: {other:?}"),
        }
    }

    /// A Word document goes as its paragraphs, a line each with one blank line at most between them,
    /// and its rows, cells between ` | `: a run's tab and break are text, a tab stop of the
    /// paragraph's is not; a tracked insertion is in, a deletion out; a field gives its result, not
    /// its code; a text box goes once; a table inside a cell stays in that cell.
    #[test]
    fn a_word_document_goes_as_its_paragraphs_and_tables() {
        let data = docx(concat!(
            "<w:p><w:pPr><w:tabs><w:tab w:val=\"left\" w:pos=\"720\"/></w:tabs></w:pPr>",
            "<w:r><w:t>Contrato de servicio</w:t></w:r></w:p><w:p/><w:p/>",
            "<w:p><w:r><w:t xml:space=\"preserve\">Precio: </w:t></w:r>",
            "<w:del w:id=\"1\" w:author=\"A\"><w:r><w:delText>USD 900</w:delText></w:r></w:del>",
            "<w:ins w:id=\"2\" w:author=\"A\"><w:r><w:t>USD 1.200</w:t></w:r></w:ins>",
            "<w:r><w:tab/><w:t>Fecha&#58; 15/01/2027</w:t></w:r></w:p>",
            "<w:p><w:r><w:t>Línea uno</w:t><w:br/><w:t>Línea dos &amp; tres</w:t></w:r></w:p>",
            "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>",
            "<w:r><w:instrText xml:space=\"preserve\"> PAGE </w:instrText></w:r>",
            "<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>7</w:t></w:r>",
            "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>",
            "<w:tbl>",
            "<w:tr><w:tc><w:p><w:r><w:t>Producto</w:t></w:r></w:p></w:tc>",
            "<w:tc><w:p><w:r><w:t>Precio</w:t></w:r></w:p></w:tc></w:tr>",
            "<w:tr><w:tc><w:p><w:r><w:t>Plan</w:t></w:r></w:p><w:p><w:r><w:t>anual</w:t></w:r></w:p></w:tc>",
            "<w:tc><w:p><w:r><w:t>1.200</w:t></w:r></w:p></w:tc></w:tr>",
            "<w:tr><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>",
            "<w:tr><w:tc><w:p><w:r><w:t>Extras</w:t></w:r></w:p></w:tc><w:tc><w:tbl>",
            "<w:tr><w:tc><w:p><w:r><w:t>Soporte</w:t></w:r></w:p></w:tc>",
            "<w:tc><w:p><w:r><w:t>200</w:t></w:r></w:p></w:tc></w:tr>",
            "<w:tr><w:tc><w:p><w:r><w:t>Viajes</w:t></w:r></w:p></w:tc>",
            "<w:tc><w:p><w:r><w:t>50</w:t></w:r></w:p></w:tc></w:tr>",
            "</w:tbl><w:p/></w:tc></w:tr>",
            "</w:tbl>",
            "<w:p><w:r><mc:AlternateContent><mc:Choice Requires=\"wps\"><w:drawing><w:txbxContent>",
            "<w:p><w:r><w:t>En la caja</w:t></w:r></w:p></w:txbxContent></w:drawing></mc:Choice>",
            "<mc:Fallback><w:pict><w:txbxContent><w:p><w:r><w:t>En la caja</w:t></w:r></w:p>",
            "</w:txbxContent></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>",
        ));
        assert_eq!(
            text_of(&data, 1_000),
            (
                WORD,
                "Contrato de servicio\n\nPrecio: USD 1.200\tFecha: 15/01/2027\nLínea uno\n\
                 Línea dos & tres\n7\n\nProducto | Precio\nPlan anual | 1.200\n\
                 Extras | Soporte / 200; Viajes / 50\n\nEn la caja"
                    .to_string()
            )
        );
        // Cut where the limit is, with a line that says so and no offset: the blob is the file.
        let (_, cut) = text_of(&data, 20);
        assert_eq!(
            cut,
            "Contrato de servicio\n[cut at 20 characters of the Word document's text]"
        );
        assert_eq!(text_of(&docx("<w:p/>"), 1_000).1, "[it holds no text]");
    }

    /// The workbook of the tests below: a sheet with every kind of cell, a hidden one, a chart and an
    /// empty one; shared strings with runs, a phonetic guide and an escaped line break; styles with
    /// a date, a percentage, a date of its own code, a time and a date with a time, and number
    /// formats that are not the cells' (`cellStyleXfs`, `dxfs`), which must not count.
    fn xlsx(workbook_pr: &str) -> Vec<u8> {
        const MAIN: &str = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"";
        const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let workbook = format!(
            "<workbook {MAIN} xmlns:r=\"{REL}\">{workbook_pr}<sheets>\
             <sheet name=\"Ventas &amp; Costos\" sheetId=\"1\" r:id=\"rId1\"/>\
             <sheet name=\"Notas\" sheetId=\"2\" state=\"hidden\" r:id=\"rId2\"/>\
             <sheet name=\"Gráfico\" sheetId=\"3\" r:id=\"rId3\"/>\
             <sheet name=\"Vacía\" sheetId=\"4\" r:id=\"rId4\"/></sheets></workbook>"
        );
        let rels = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rId1\" Type=\"{REL}/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
             <Relationship Id=\"rId2\" Type=\"{REL}/worksheet\" Target=\"/xl/worksheets/sheet2.xml\"/>\
             <Relationship Id=\"rId3\" Type=\"{REL}/chartsheet\" Target=\"chartsheets/sheet1.xml\"/>\
             <Relationship Id=\"rId4\" Type=\"{REL}/worksheet\" Target=\"./worksheets/sheet3.xml\"/>\
             <Relationship Id=\"rId5\" Type=\"{REL}/sharedStrings\" Target=\"sharedStrings.xml\"/>\
             <Relationship Id=\"rId6\" Type=\"{REL}/styles\" Target=\"styles.xml\"/>\
             <Relationship Id=\"rId7\" Type=\"{REL}/hyperlink\" Target=\"https://example.com\" \
             TargetMode=\"External\"/></Relationships>"
        );
        let strings = format!(
            "<sst {MAIN} count=\"5\" uniqueCount=\"5\"><si><t>Producto</t></si><si><t>Precio</t></si>\
             <si><r><t>Plan</t></r><r><rPr><b/></rPr><t xml:space=\"preserve\"> anual, con \
             \"soporte\"</t></r></si><si><t>東京</t><rPh sb=\"0\" eb=\"2\"><t>トウキョウ</t></rPh>\
             <phoneticPr fontId=\"1\"/></si><si><t>dos_x000A_líneas_x005F_x0041_</t></si></sst>"
        );
        let styles = format!(
            "<styleSheet {MAIN}><numFmts count=\"1\"><numFmt numFmtId=\"164\" \
             formatCode=\"dd/mm/yyyy;@\"/></numFmts><cellStyleXfs count=\"1\"><xf numFmtId=\"14\"/>\
             </cellStyleXfs><cellXfs count=\"7\"><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/>\
             <xf numFmtId=\"10\"/><xf numFmtId=\"164\"/><xf numFmtId=\"20\"/><xf numFmtId=\"22\"/>\
             <xf numFmtId=\"2\"/></cellXfs><dxfs count=\"1\"><dxf><numFmt numFmtId=\"2\" \
             formatCode=\"yyyy\"/></dxf></dxfs></styleSheet>"
        );
        let sheet1 = format!(
            "<worksheet {MAIN}><dimension ref=\"A1:E7\"/><sheetData>\
             <row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\" t=\"s\"><v>1</v></c>\
             <c r=\"C1\" t=\"inlineStr\"><is><t>Fecha</t></is></c></row>\
             <row r=\"2\"><c r=\"A2\" t=\"s\"><v>2</v></c><c r=\"B2\"><f>0.1+0.2</f>\
             <v>0.30000000000000004</v></c><c r=\"C2\" s=\"1\"><v>46370</v></c>\
             <c r=\"E2\" t=\"b\"><v>1</v></c></row>\
             <row r=\"3\"><c r=\"A3\" t=\"s\"><v>3</v></c><c r=\"B3\" s=\"2\"><v>0.155</v></c>\
             <c r=\"C3\" s=\"3\"><v>46370</v></c><c r=\"D3\" t=\"e\"><v>#DIV/0!</v></c>\
             <c r=\"E3\" s=\"6\"><v>3.5</v></c></row>\
             <row r=\"4\"><c r=\"A4\" t=\"s\"><v>4</v></c><c r=\"B4\" s=\"4\">\
             <v>0.52083333333333337</v></c><c r=\"C4\" s=\"5\"><v>46370.75</v></c>\
             <c r=\"D4\" t=\"str\"><f>A1&amp;\"!\"</f><v>Producto!</v></c></row>\
             <row r=\"5\"><c r=\"A5\" s=\"1\"/><c r=\"B5\"/></row>\
             <row r=\"7\"><c r=\"B7\"><v>45000</v></c><c t=\"inlineStr\"><is><t xml:space=\
             \"preserve\"> con espacio </t></is></c><c r=\"D7\" s=\"1\"/></row>\
             </sheetData><mergeCells count=\"1\"><mergeCell ref=\"A1:A2\"/></mergeCells>\
             <headerFooter><oddHeader>Confidencial</oddHeader></headerFooter></worksheet>"
        );
        let sheet2 = format!(
            "<worksheet {MAIN}><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>interna\
             </t></is></c><c r=\"B1\" s=\"1\"><v>0</v></c></row></sheetData></worksheet>"
        );
        let sheet3 = format!("<worksheet {MAIN}><sheetData/></worksheet>");
        package(&[
            ("[Content_Types].xml", "<Types/>"),
            ("xl/workbook.xml", workbook.as_str()),
            ("xl/_rels/workbook.xml.rels", rels.as_str()),
            ("xl/sharedStrings.xml", strings.as_str()),
            ("xl/styles.xml", styles.as_str()),
            ("xl/worksheets/sheet1.xml", sheet1.as_str()),
            ("xl/worksheets/sheet2.xml", sheet2.as_str()),
            ("xl/worksheets/sheet3.xml", sheet3.as_str()),
        ])
    }

    /// An Excel workbook goes as its sheets in its order, each a line that names it and its rows as
    /// CSV, from its first column: shared and inline strings, a formula's saved value, numbers to the
    /// 15 digits Excel keeps, dates and times as ISO writes them, a percentage with its sign, TRUE
    /// and FALSE, an error as written. A row with nothing is no line; nor are the cells at a row's
    /// end with nothing. A chart says so, and an empty sheet too.
    #[test]
    fn an_excel_workbook_goes_as_its_sheets_in_csv() {
        let text = "Sheet: Ventas & Costos\n\
                    Producto,Precio,Fecha\n\
                    \"Plan anual, con \"\"soporte\"\"\",0.3,2026-12-14,,TRUE\n\
                    東京,15.5%,2026-12-14,#DIV/0!,3.5\n\
                    \"dos\nlíneas_x0041_\",12:30,2026-12-14 18:00,Producto!\n\
                    ,45000,\" con espacio \"\n\
                    \n\
                    Sheet: Notas (hidden)\n\
                    interna,0\n\
                    \n\
                    Sheet: Gráfico\n\
                    [a chart, not a sheet of cells: not read]\n\
                    \n\
                    Sheet: Vacía\n\
                    [empty]";
        assert_eq!(
            text_of(&xlsx("<workbookPr/>"), 10_000),
            (EXCEL, text.to_string())
        );
        // A workbook whose dates count from 1904: day 0 is a date.
        assert_eq!(
            text_of(&xlsx("<workbookPr date1904=\"1\"/>"), 10_000).1,
            text.replace("2026-12-14", "2030-12-15")
                .replace("interna,0", "interna,1904-01-01")
        );
        // Cut at the limit, the sheets after it not read.
        assert_eq!(
            text_of(&xlsx("<workbookPr/>"), 30).1,
            "Sheet: Ventas & Costos\nProduct\n[cut at 30 characters of the Excel workbook's text]"
        );
    }

    /// Numbers and dates as Excel shows them: by the format's code when the file writes one (its
    /// quoted text, brackets and escapes write no date), else by Excel's built-in formats; days
    /// from 1899-12-31, past Excel's 1900-02-29 from 1899-12-30.
    #[test]
    fn numbers_and_dates_go_as_excel_shows_them() {
        for (code, shown) in [
            ("General", Shown::Number),
            ("#,##0.00 \"m\"", Shown::Number),
            ("[Red]#,##0;[Blue]-#,##0", Shown::Number),
            ("0.00E+00", Shown::Number),
            ("0.0%", Shown::Percent),
            ("[$-409]mmmm d, yyyy", Shown::Date),
            ("mmm", Shown::Date),
            ("yyyy\\-mm", Shown::Date),
            ("h:mm AM/PM", Shown::Time),
            ("mm:ss", Shown::Time),
            ("m/d/yy h:mm", Shown::DateTime),
            ("[h]:mm:ss", Shown::Duration),
        ] {
            assert_eq!(shown_by_code(code), shown, "{code}");
        }
        assert_eq!(shown_as(14, None), Shown::Date);
        assert_eq!(shown_as(14, Some("0.00")), Shown::Number);
        assert_eq!(shown_as(3, None), Shown::Number);
        for (serial, date) in [
            (1.0, "1900-01-01"),
            (59.0, "1900-02-28"),
            (60.0, "1900-02-29"),
            (61.0, "1900-03-01"),
            (46_370.0, "2026-12-14"),
        ] {
            assert_eq!(
                serial_text(serial, Shown::Date, false).as_deref(),
                Some(date)
            );
        }
        assert_eq!(serial_text(-1.0, Shown::Date, false), None);
        assert_eq!(
            serial_text(0.5 + 1.0 / 86_400.0, Shown::Time, false).as_deref(),
            Some("12:00:01")
        );
        assert_eq!(duration(1.5).as_deref(), Some("36:00:00"));
        for (value, text) in [
            (1.0 / 3.0, "0.333333333333333"),
            (-0.0, "0"),
            (1e20, "1e20"),
            (1e-10, "1e-10"),
            (-5.25, "-5.25"),
        ] {
            assert_eq!(number(value), text);
        }
        assert_eq!(shown_number("x1", Shown::Date, false), "x1");
        assert_eq!(shown_number("-3", Shown::Date, false), "-3");
    }

    /// What is not read says why, for the model to ask for another form: an old binary Office file,
    /// one with a password, one that cannot be read, one too large unpacked. A zip that is no Word
    /// document nor Excel workbook, or no zip, is not an Office file here.
    #[test]
    fn an_office_file_not_read_says_why() {
        assert!(not_read(&old_xls()).contains("old binary form"), "old");
        let mut encrypted = OLE2_MAGIC.to_vec();
        encrypted.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
        assert!(not_read(&encrypted).contains("password"), "encrypted");
        let broken = docx("<w:p><w:r><w:t>sin cerrar</w:r></w:p>");
        assert_eq!(
            not_read(&broken),
            "it looks like a Word document but could not be read: ask for it again, or as a PDF"
        );
        // Over the most it may unpack: 2 MB of paragraphs with 1 MB allowed.
        let paragraph = "<w:p><w:r><w:t>relleno</w:t></w:r></w:p>";
        let body = paragraph.repeat(2 * 1024 * 1024 / paragraph.len());
        let large = packed(
            &[(WORD_BODY, body.as_str())],
            zip::CompressionMethod::Stored,
        );
        assert_eq!(
            office_text_within(&large, usize::MAX, 1024 * 1024),
            Some(OfficeRead::NotRead(
                "its contents are over 1 MB unpacked, the most a document may have".to_string()
            ))
        );
        // Within its limit of characters it stops before the cap: what it read is enough.
        assert!(matches!(
            office_text_within(&large, 100, 1024 * 1024),
            Some(OfficeRead::Text { .. })
        ));
        let odt = package(&[("mimetype", "application/vnd.oasis.opendocument.text")]);
        assert_eq!(office_text(&odt, 1_000), None);
        assert_eq!(office_text(b"PK\x03\x04\0", 1_000), None);
        assert_eq!(office_text(b"%PDF-1.7", 1_000), None);
    }
}
