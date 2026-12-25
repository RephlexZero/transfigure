//! RTF reading: a tokenizer, then a group stack that feeds the document
//! model. Paragraphs, emphasis, lists, tables and links are kept; headings
//! come from outline levels, heading styles or, failing those, font size
//! (RTF rarely marks headings semantically). Pictures, headers and other
//! destinations that are not body text are skipped and counted.

use std::collections::HashMap;

use encoding_rs::{Encoding, WINDOWS_1252};
use formats::{Fault, Report};

use super::docx::{Item, group_lists};
use super::old::{
    Block, Doc, Inlines, NoteList, Omitted, Span, Style, hyperlink_target, normalize_inlines,
    push_text,
};

const MAX_GROUP_DEPTH: usize = 200;
const DEFAULT_SIZE: u16 = 24;

// ── Tokens ──────────────────────────────────────────────

#[derive(Debug, PartialEq)]
enum Token<'a> {
    Open,
    Close,
    Word(&'a str, Option<i32>),
    /// `\'xx`
    Byte(u8),
    /// A control symbol such as `\~` or `\*`.
    Symbol(u8),
    Text(&'a [u8]),
}

struct Tokens<'a> {
    input: &'a [u8],
    at: usize,
}

impl<'a> Tokens<'a> {
    fn new(input: &'a [u8]) -> Self {
        Tokens { input, at: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.at).copied()
    }

    fn hex_digit(&self, offset: usize) -> Option<u32> {
        self.input
            .get(self.at + offset)
            .and_then(|b| char::from(*b).to_digit(16))
    }

    /// What follows a backslash.
    fn control(&mut self) -> Option<Token<'a>> {
        let first = self.peek()?;
        self.at += 1;
        if first == b'\'' {
            return Some(match (self.hex_digit(0), self.hex_digit(1)) {
                (Some(high), Some(low)) => {
                    self.at += 2;
                    Token::Byte((high * 16 + low) as u8)
                }
                _ => Token::Symbol(b'\''),
            });
        }
        if !first.is_ascii_alphabetic() {
            return Some(match first {
                b'\r' | b'\n' => Token::Word("par", None),
                other => Token::Symbol(other),
            });
        }
        let start = self.at - 1;
        while self.peek().is_some_and(|b| b.is_ascii_alphabetic()) {
            self.at += 1;
        }
        let name = std::str::from_utf8(&self.input[start..self.at]).unwrap_or_default();
        let param = self.parameter();
        if self.peek() == Some(b' ') {
            self.at += 1;
        }
        if name == "bin" {
            let length = param.unwrap_or(0).max(0) as usize;
            self.at = self.at.saturating_add(length).min(self.input.len());
        }
        Some(Token::Word(name, param))
    }

    fn parameter(&mut self) -> Option<i32> {
        let negative = self.peek() == Some(b'-');
        let from = self.at + usize::from(negative);
        let mut end = from;
        while self.input.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if end == from {
            return None;
        }
        let magnitude = self.input[from..end].iter().fold(0i32, |n, d| {
            n.saturating_mul(10).saturating_add(i32::from(d - b'0'))
        });
        self.at = end;
        Some(if negative { -magnitude } else { magnitude })
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            match self.peek()? {
                b'{' => {
                    self.at += 1;
                    return Some(Token::Open);
                }
                b'}' => {
                    self.at += 1;
                    return Some(Token::Close);
                }
                b'\\' => {
                    self.at += 1;
                    if let Some(token) = self.control() {
                        return Some(token);
                    }
                }
                b'\r' | b'\n' => self.at += 1,
                _ => {
                    let start = self.at;
                    while self
                        .peek()
                        .is_some_and(|b| !matches!(b, b'{' | b'}' | b'\\' | b'\r' | b'\n'))
                    {
                        self.at += 1;
                    }
                    return Some(Token::Text(&self.input[start..self.at]));
                }
            }
        }
    }
}

// ── Code pages ──────────────────────────────────────────

/// The Windows code page a font's `\fcharset` stands for. Charset 0 is the
/// document's own ANSI page, so it has none of its own.
fn charset_code_page(charset: i32) -> Option<u16> {
    Some(match charset {
        77 => 10000,
        128 => 932,
        129 => 949,
        130 => 1361,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        _ => return None,
    })
}

fn encoding_for(code_page: u16) -> &'static Encoding {
    let label = match code_page {
        65001 => "utf-8".to_string(),
        932 => "shift_jis".to_string(),
        936 => "gbk".to_string(),
        949 | 1361 => "euc-kr".to_string(),
        950 => "big5".to_string(),
        874 => "windows-874".to_string(),
        10000 => "macintosh".to_string(),
        1250..=1258 => format!("windows-{code_page}"),
        _ => "windows-1252".to_string(),
    };
    Encoding::for_label(label.as_bytes()).unwrap_or(WINDOWS_1252)
}

// ── Reading state ───────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dest {
    Body,
    /// Not body text; still watched for pictures, text boxes and equations.
    Skip,
    FontTable,
    StyleSheet,
    FieldInstruction,
    ListLabel,
    Note,
}

#[derive(Clone, Default)]
struct ParagraphProps {
    style: Option<i32>,
    outline: Option<u8>,
    /// The list (`\ls`) and the level in it (`\ilvl`).
    list: Option<(i32, u8)>,
    in_table: bool,
}

#[derive(Clone)]
struct State {
    dest: Dest,
    /// The next control word names a destination (`\*` came just before it).
    names_destination: bool,
    bold: bool,
    italic: bool,
    strike: bool,
    sup: bool,
    sub: bool,
    hidden: bool,
    size: u16,
    font: i32,
    chars_after_unicode: usize,
    chars_to_skip: usize,
    link: Option<String>,
    /// Word writes each picture twice; the second copy is not counted.
    repeated_picture: bool,
    style_being_defined: Option<i32>,
    paragraph: ParagraphProps,
}

impl State {
    fn outermost() -> Self {
        State {
            dest: Dest::Body,
            names_destination: false,
            bold: false,
            italic: false,
            strike: false,
            sup: false,
            sub: false,
            hidden: false,
            size: DEFAULT_SIZE,
            font: 0,
            chars_after_unicode: 1,
            chars_to_skip: 0,
            link: None,
            repeated_picture: false,
            style_being_defined: None,
            paragraph: ParagraphProps::default(),
        }
    }

    fn plain(&mut self) {
        self.bold = false;
        self.italic = false;
        self.strike = false;
        self.sup = false;
        self.sub = false;
        self.hidden = false;
        self.size = DEFAULT_SIZE;
    }
}

#[derive(Default)]
struct StyleDef {
    name: String,
    outline: Option<u8>,
    based_on: Option<i32>,
}

struct ListMarker {
    list: i32,
    level: u8,
    ordered: bool,
    start: u32,
}

/// A paragraph waiting to learn whether it is a heading, which depends on
/// the body size of the whole document.
struct RawParagraph {
    inlines: Inlines,
    smallest_size: u16,
    outline: Option<u8>,
    list: Option<ListMarker>,
}

enum Raw {
    Paragraph(RawParagraph),
    Table(Vec<Vec<Inlines>>),
}

struct Reader {
    stack: Vec<State>,
    too_deep: usize,
    ansi_code_page: u16,
    font_code_pages: HashMap<i32, u16>,
    font_being_defined: i32,
    styles: HashMap<i32, StyleDef>,

    bytes: Vec<u8>,
    units: Vec<u16>,

    field_instruction: String,
    field_link: Option<String>,
    list_label: String,
    finished_label: Option<String>,

    notes: NoteList,
    note_count: usize,
    note: Inlines,
    paragraph: Inlines,
    smallest_size: u16,
    in_row: bool,
    cell: Vec<Inlines>,
    row: Vec<Inlines>,
    table: Vec<Vec<Inlines>>,
    /// The right edge of each cell in the row being read (`\cellx`), and
    /// those of the rows kept in `table`.
    edges: Vec<i64>,
    table_edges: Vec<Vec<i64>>,

    raw: Vec<Raw>,
    size_chars: HashMap<u16, usize>,
    omitted: Omitted,
}

pub fn read(input: &[u8], report: &mut Report) -> Result<Doc, Fault> {
    if !input.trim_ascii_start().starts_with(b"{\\rtf") {
        return Err(
            "This doesn’t look like an RTF file. Its name may have the wrong ending.".into(),
        );
    }
    let mut reader = Reader::new();
    for token in Tokens::new(input) {
        reader.token(token);
    }
    Ok(reader.finish(report))
}

impl Reader {
    fn new() -> Self {
        Reader {
            stack: vec![State::outermost()],
            too_deep: 0,
            ansi_code_page: 1252,
            font_code_pages: HashMap::new(),
            font_being_defined: 0,
            styles: HashMap::new(),
            bytes: Vec::new(),
            units: Vec::new(),
            field_instruction: String::new(),
            field_link: None,
            list_label: String::new(),
            finished_label: None,
            notes: NoteList::default(),
            note_count: 0,
            note: Vec::new(),
            paragraph: Vec::new(),
            smallest_size: u16::MAX,
            in_row: false,
            cell: Vec::new(),
            row: Vec::new(),
            table: Vec::new(),
            edges: Vec::new(),
            table_edges: Vec::new(),
            raw: Vec::new(),
            size_chars: HashMap::new(),
            omitted: Omitted::default(),
        }
    }

    fn state(&mut self) -> &mut State {
        self.stack
            .last_mut()
            .expect("the outermost group is never closed")
    }

    fn dest(&self) -> Dest {
        self.stack.last().expect("the outermost group").dest
    }

    // ── Tokens ──

    fn token(&mut self, token: Token) {
        match token {
            Token::Text(_) | Token::Byte(_) if self.dest() == Dest::Skip => return,
            Token::Text(bytes) => {
                for b in bytes {
                    self.add_byte(*b);
                }
                return;
            }
            Token::Byte(b) => {
                self.add_byte(b);
                return;
            }
            Token::Word("u", param) => {
                self.add_unicode(param.unwrap_or(0));
                return;
            }
            // Written between the two halves of a surrogate pair, so it must
            // not end the text run.
            Token::Word("uc", param) => {
                self.state().chars_after_unicode = param.unwrap_or(1).max(0) as usize;
                return;
            }
            _ => {}
        }
        self.flush_text();
        self.state().chars_to_skip = 0;
        match token {
            Token::Open => self.open_group(),
            Token::Close => self.close_group(),
            Token::Word(name, param) => self.word(name, param),
            Token::Symbol(b'*') => self.state().names_destination = true,
            Token::Symbol(b'~') => self.emit("\u{a0}"),
            Token::Symbol(b'_') => self.emit("\u{2011}"),
            Token::Symbol(c @ (b'\\' | b'{' | b'}')) => self.emit(&char::from(c).to_string()),
            _ => {}
        }
    }

    fn open_group(&mut self) {
        if self.stack.len() >= MAX_GROUP_DEPTH {
            self.too_deep += 1;
            return;
        }
        let mut inner = self.stack.last().expect("the outermost group").clone();
        inner.names_destination = false;
        self.stack.push(inner);
    }

    fn close_group(&mut self) {
        if self.too_deep > 0 {
            self.too_deep -= 1;
            return;
        }
        if self.stack.len() <= 1 {
            return;
        }
        let closed = self.stack.pop().expect("checked above");
        if closed.dest == self.dest() {
            return;
        }
        match closed.dest {
            Dest::FieldInstruction => {
                self.field_link = hyperlink_target(&self.field_instruction);
                self.field_instruction.clear();
            }
            Dest::ListLabel => {
                self.finished_label = Some(std::mem::take(&mut self.list_label));
            }
            Dest::Note => {
                let text = normalize_inlines(std::mem::take(&mut self.note));
                self.notes.add(vec![Block::Para(text)]);
            }
            _ => {}
        }
    }

    fn word(&mut self, name: &str, param: Option<i32>) {
        self.count_left_out(name);
        if std::mem::take(&mut self.state().names_destination) {
            return self.extension_destination(name);
        }
        match self.dest() {
            Dest::Skip | Dest::FieldInstruction => {}
            Dest::FontTable => self.font_word(name, param),
            Dest::StyleSheet => self.style_word(name, param),
            Dest::Body | Dest::ListLabel | Dest::Note => self.body_word(name, param),
        }
    }

    fn count_left_out(&mut self, name: &str) {
        match name {
            "pict" if !self.stack.last().is_some_and(|s| s.repeated_picture) => {
                self.omitted.pictures += 1
            }
            "object" => self.omitted.objects += 1,
            "shptxt" => self.omitted.text_boxes += 1,
            "mmath" | "moMath" => self.omitted.equations += 1,
            _ => {}
        }
    }

    /// `{\*\word …}`: a destination only some readers know, which the others
    /// are told to skip.
    fn extension_destination(&mut self, name: &str) {
        match name {
            "fldinst" => self.state().dest = Dest::FieldInstruction,
            "shppict" => {}
            "nonshppict" => {
                self.state().repeated_picture = true;
                self.state().dest = Dest::Skip;
            }
            "listtext" => self.state().dest = Dest::ListLabel,
            "footnote" => self.start_note(),
            _ => self.state().dest = Dest::Skip,
        }
    }

    fn font_word(&mut self, name: &str, param: Option<i32>) {
        let value = param.unwrap_or(0);
        match name {
            "f" => self.font_being_defined = value,
            "fcharset" => {
                if let Some(page) = charset_code_page(value) {
                    self.font_code_pages.insert(self.font_being_defined, page);
                }
            }
            "cpg" => {
                self.font_code_pages
                    .insert(self.font_being_defined, value.clamp(0, 65535) as u16);
            }
            _ => {}
        }
    }

    fn style_word(&mut self, name: &str, param: Option<i32>) {
        let value = param.unwrap_or(0);
        match name {
            "s" => {
                self.state().style_being_defined = Some(value);
                self.styles.entry(value).or_default();
            }
            "outlinelevel" => {
                if let Some(id) = self.state().style_being_defined {
                    self.styles.entry(id).or_default().outline = outline_level(value);
                }
            }
            "sbasedon" => {
                if let Some(id) = self.state().style_being_defined {
                    self.styles.entry(id).or_default().based_on = Some(value);
                }
            }
            _ => {}
        }
    }

    fn body_word(&mut self, name: &str, param: Option<i32>) {
        let on = param != Some(0);
        if self.dest() == Dest::Note && matches!(name, "par" | "sect" | "page" | "line") {
            return self.emit(" ");
        }
        match name {
            "par" | "sect" | "page" => self.end_paragraph(),
            "line" => self.paragraph.push(Span::line_break()),
            "tab" => self.emit("\t"),
            "emdash" => self.emit("\u{2014}"),
            "endash" => self.emit("\u{2013}"),
            "bullet" => self.emit("\u{2022}"),
            "lquote" => self.emit("\u{2018}"),
            "rquote" => self.emit("\u{2019}"),
            "ldblquote" => self.emit("\u{201c}"),
            "rdblquote" => self.emit("\u{201d}"),
            "emspace" | "enspace" | "qmspace" => self.emit(" "),
            "cell" => self.end_cell(),
            "row" => self.end_row(),
            "trowd" => {
                self.in_row = true;
                self.edges.clear();
            }
            "cellx" => self.edges.push(i64::from(param.unwrap_or(0))),
            "intbl" => self.state().paragraph.in_table = true,
            "pard" => self.state().paragraph = ParagraphProps::default(),
            "plain" => self.state().plain(),
            "b" => self.state().bold = on,
            "i" => self.state().italic = on,
            "strike" | "striked" => self.state().strike = on,
            "super" => {
                self.state().sup = on;
                self.state().sub = false;
            }
            "sub" => {
                self.state().sub = on;
                self.state().sup = false;
            }
            "nosupersub" => {
                self.state().sup = false;
                self.state().sub = false;
            }
            "v" => self.state().hidden = on,
            "fs" => self.state().size = param.unwrap_or(0).clamp(1, 1000) as u16,
            "f" => self.state().font = param.unwrap_or(0),
            "s" => self.state().paragraph.style = param,
            "outlinelevel" => self.state().paragraph.outline = outline_level(param.unwrap_or(9)),
            "ls" => {
                let level = self.state().paragraph.list.map_or(0, |(_, level)| level);
                self.state().paragraph.list = Some((param.unwrap_or(0), level));
            }
            "ilvl" => {
                let list = self.state().paragraph.list.map_or(0, |(list, _)| list);
                let level = param.unwrap_or(0).clamp(0, 8) as u8;
                self.state().paragraph.list = Some((list, level));
            }
            "ansicpg" => self.ansi_code_page = param.unwrap_or(1252).clamp(0, 65535) as u16,
            "mac" => self.ansi_code_page = 10000,
            "deff" => self.state().font = param.unwrap_or(0),
            "field" => self.field_link = None,
            "fldrslt" => {
                let link = self.field_link.clone();
                self.state().link = link;
            }
            "fldinst" => self.state().dest = Dest::FieldInstruction,
            "listtext" | "pntext" => self.state().dest = Dest::ListLabel,
            "fonttbl" => self.state().dest = Dest::FontTable,
            "stylesheet" => self.state().dest = Dest::StyleSheet,
            "nonshppict" => {
                self.state().repeated_picture = true;
                self.state().dest = Dest::Skip;
            }
            "colortbl" | "info" | "header" | "headerl" | "headerr" | "headerf" | "footer"
            | "footerl" | "footerr" | "footerf" | "pict" | "object" | "listtable"
            | "listoverridetable" | "revtbl" | "rsidtbl" | "generator" | "themedata"
            | "colorschememapping" | "latentstyles" | "datastore" | "xmlnstbl" | "background"
            | "shpinst" => self.state().dest = Dest::Skip,
            "footnote" => self.start_note(),
            _ => {}
        }
    }

    /// The text of a footnote goes to the Notes list; a marker stands for
    /// it in the paragraph.
    fn start_note(&mut self) {
        self.note_count += 1;
        let marker = format!("[{}]", self.note_count);
        let state = self.stack.last().expect("the outermost group");
        let style = Style {
            bold: state.bold,
            italic: state.italic,
            ..Style::default()
        };
        push_text(&mut self.paragraph, &marker, style, None);
        self.state().dest = Dest::Note;
    }

    // ── Text ──

    fn add_byte(&mut self, byte: u8) {
        if self.skipping_fallback() {
            return;
        }
        self.flush_units();
        self.bytes.push(byte);
    }

    fn add_unicode(&mut self, value: i32) {
        if self.dest() == Dest::Skip {
            return;
        }
        self.flush_bytes();
        self.units.push(value as u16);
        let state = self.state();
        state.chars_to_skip = state.chars_after_unicode;
    }

    /// The plain characters after `\uN` stand in for it, for readers that
    /// cannot show it.
    fn skipping_fallback(&mut self) -> bool {
        let state = self.state();
        if state.chars_to_skip == 0 {
            return false;
        }
        state.chars_to_skip -= 1;
        true
    }

    fn flush_text(&mut self) {
        self.flush_bytes();
        self.flush_units();
    }

    fn flush_bytes(&mut self) {
        if self.bytes.is_empty() {
            return;
        }
        let bytes = std::mem::take(&mut self.bytes);
        let font = self.stack.last().expect("the outermost group").font;
        let page = self
            .font_code_pages
            .get(&font)
            .copied()
            .unwrap_or(self.ansi_code_page);
        let (text, _) = encoding_for(page).decode_without_bom_handling(&bytes);
        self.emit(&text);
    }

    fn flush_units(&mut self) {
        if self.units.is_empty() {
            return;
        }
        let units = std::mem::take(&mut self.units);
        self.emit(&String::from_utf16_lossy(&units));
    }

    fn emit(&mut self, text: &str) {
        match self.dest() {
            Dest::Body => self.emit_body(text),
            Dest::FieldInstruction => self.field_instruction.push_str(text),
            Dest::ListLabel => self.list_label.push_str(text),
            Dest::Note => push_text(&mut self.note, text, Style::default(), None),
            Dest::StyleSheet => self.emit_style_name(text),
            Dest::Skip | Dest::FontTable => {}
        }
    }

    fn emit_body(&mut self, text: &str) {
        let state = self.stack.last().expect("the outermost group");
        if state.hidden {
            return;
        }
        let style = Style {
            bold: state.bold,
            italic: state.italic,
            strike: state.strike,
            sup: state.sup,
            sub: state.sub,
            ..Style::default()
        };
        let size = state.size;
        if text.chars().any(|c| !c.is_whitespace()) {
            self.smallest_size = self.smallest_size.min(size);
            *self.size_chars.entry(size).or_default() += text.chars().count();
        }
        let link = state.link.clone();
        push_text(&mut self.paragraph, text, style, link.as_deref());
    }

    fn emit_style_name(&mut self, text: &str) {
        if let Some(id) = self.state().style_being_defined {
            self.styles.entry(id).or_default().name.push_str(text);
        }
    }

    // ── Paragraphs and tables ──

    fn take_paragraph(&mut self) -> (Inlines, u16) {
        let inlines = normalize_inlines(std::mem::take(&mut self.paragraph));
        let smallest = std::mem::replace(&mut self.smallest_size, u16::MAX);
        (inlines, smallest)
    }

    fn end_paragraph(&mut self) {
        let props = self
            .stack
            .last()
            .expect("the outermost group")
            .paragraph
            .clone();
        let (inlines, smallest_size) = self.take_paragraph();
        let label = self.finished_label.take();
        if props.in_table || self.in_row {
            if !inlines.is_empty() {
                self.cell.push(inlines);
            }
            return;
        }
        self.flush_table();
        if inlines.is_empty() {
            return;
        }
        let outline = props
            .outline
            .or_else(|| props.style.and_then(|id| self.style_outline(id)));
        let list = match (props.list, label) {
            (Some((list, level)), label) => Some(list_marker(list, level, label.as_deref())),
            (None, Some(label)) => Some(list_marker(0, 0, Some(&label))),
            (None, None) => None,
        };
        self.raw.push(Raw::Paragraph(RawParagraph {
            inlines,
            smallest_size,
            outline,
            list,
        }));
    }

    fn end_cell(&mut self) {
        let (inlines, _) = self.take_paragraph();
        if !inlines.is_empty() {
            self.cell.push(inlines);
        }
        let mut joined: Inlines = Vec::new();
        for (i, paragraph) in std::mem::take(&mut self.cell).into_iter().enumerate() {
            if i > 0 {
                joined.push(Span::line_break());
            }
            joined.extend(paragraph);
        }
        self.row.push(joined);
    }

    fn end_row(&mut self) {
        if !self.cell.is_empty() || !self.paragraph.is_empty() {
            self.end_cell();
        }
        let row = std::mem::take(&mut self.row);
        if !row.is_empty() {
            self.table.push(row);
            self.table_edges.push(std::mem::take(&mut self.edges));
        }
        self.in_row = false;
    }

    fn flush_table(&mut self) {
        if !self.table.is_empty() {
            let rows = std::mem::take(&mut self.table);
            let edges = std::mem::take(&mut self.table_edges);
            self.raw.push(Raw::Table(spread_spans(rows, &edges)));
        }
    }

    /// The outline level a paragraph style gives, through the styles it is
    /// based on.
    fn style_outline(&self, id: i32) -> Option<u8> {
        let mut current = Some(id);
        for _ in 0..8 {
            let style = self.styles.get(&current?)?;
            if let Some(level) = style.outline.or_else(|| heading_name_level(&style.name)) {
                return Some(level);
            }
            current = style.based_on;
        }
        None
    }

    // ── The document ──

    fn finish(mut self, report: &mut Report) -> Doc {
        self.flush_text();
        if self.in_row {
            self.end_row();
        }
        self.end_paragraph();
        self.flush_table();

        let body_size = self
            .size_chars
            .iter()
            .max_by_key(|(size, chars)| (**chars, std::cmp::Reverse(**size)))
            .map_or(DEFAULT_SIZE, |(size, _)| *size)
            .max(1);
        let mut items = Vec::new();
        for raw in self.raw {
            match raw {
                Raw::Table(rows) => items.push(Item::Block(Block::Table(rows))),
                Raw::Paragraph(p) => items.push(paragraph_item(p, body_size)),
            }
        }
        self.omitted.report(report);
        let mut blocks = group_lists(items);
        self.notes.append_to(&mut blocks);
        Doc { blocks }
    }
}

/// A cell that spans several columns is one cell in RTF, but wider than
/// the cells in other rows. Give it the empty cells it covers, so that the
/// cells after it stay in their columns.
fn spread_spans(rows: Vec<Vec<Inlines>>, edges: &[Vec<i64>]) -> Vec<Vec<Inlines>> {
    const SAME_EDGE: i64 = 30;
    let mut grid: Vec<i64> = edges.iter().flatten().copied().collect();
    grid.sort_unstable();
    grid.dedup_by(|a, b| (*a - *b).abs() < SAME_EDGE);
    rows.into_iter()
        .zip(edges)
        .map(|(row, edges)| {
            if row.len() != edges.len() {
                return row;
            }
            let mut spread = Vec::new();
            let mut left: Option<i64> = None;
            for (cell, &right) in row.into_iter().zip(edges) {
                let columns = grid
                    .iter()
                    .filter(|&&edge| {
                        left.is_none_or(|l| edge > l + SAME_EDGE) && edge <= right + SAME_EDGE
                    })
                    .count();
                spread.push(cell);
                spread.resize(spread.len() + columns.clamp(1, 64) - 1, Vec::new());
                left = Some(right);
            }
            spread
        })
        .collect()
}

fn outline_level(value: i32) -> Option<u8> {
    u8::try_from(value).ok().filter(|level| *level < 9)
}

/// `heading 3` is outline level 2.
fn heading_name_level(name: &str) -> Option<u8> {
    let name = name.trim().trim_end_matches(';').trim().to_lowercase();
    let level: u8 = name.strip_prefix("heading ")?.trim().parse().ok()?;
    (1..=9).contains(&level).then_some(level - 1)
}

/// What the text the word processor printed in front of a list item says
/// about it: `1.` and `a)` are numbers, anything else a bullet.
fn list_marker(list: i32, level: u8, label: Option<&str>) -> ListMarker {
    let label = label.unwrap_or("").trim();
    let digits: String = label.chars().take_while(char::is_ascii_digit).collect();
    let letters = label.trim_end_matches(['.', ')']);
    let lettered = letters.len() < label.len()
        && !letters.is_empty()
        && letters.chars().all(|c| c.is_alphabetic());
    let ordered = !digits.is_empty() || lettered;
    ListMarker {
        list,
        level,
        ordered,
        start: digits.parse().unwrap_or(1),
    }
}

fn paragraph_item(p: RawParagraph, body_size: u16) -> Item {
    if let Some(level) = p.outline {
        return Item::Block(Block::Heading((level + 1).min(6), p.inlines));
    }
    if let Some(marker) = p.list {
        return Item::ListPara {
            list: marker.list.to_string(),
            level: marker.level,
            ordered: marker.ordered,
            start: marker.start,
            inlines: p.inlines,
        };
    }
    let short = p.inlines.iter().map(|s| s.text.len()).sum::<usize>() < 200;
    let ratio = f32::from(p.smallest_size) / f32::from(body_size);
    let level = match ratio {
        r if short && r >= 1.7 => Some(1),
        r if short && r >= 1.35 => Some(2),
        r if short && r >= 1.15 => Some(3),
        _ => None,
    };
    Item::Block(match level {
        Some(level) => Block::Heading(level, p.inlines),
        None => Block::Para(p.inlines),
    })
}
