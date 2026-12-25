//! RTF reading: a tokenizer, then a group stack that feeds the document
//! model. Paragraphs, emphasis, lists, tables, links and pictures are kept;
//! headings come from outline levels, heading styles or, failing those,
//! font size (RTF rarely marks headings semantically). Headers and other
//! destinations that are not body text are skipped.

use std::collections::HashMap;
use std::sync::Arc;

use encoding_rs::{Encoding, WINDOWS_1252};
use formats::{Fault, Report};

use super::assemble::{Parts, drop_dominant, hyperlink_target, is_empty, normalise, push_text};
use super::docx::{Item, group_lists};
use super::model::{
    Align, Block, Body, Cell, Dir, Doc, Inline, Marks, PageBox, Para, Shift, Style, Table,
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
    /// The raw bytes that `\binN` announces.
    Bin(&'a [u8]),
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
            let end = self.at.saturating_add(length).min(self.input.len());
            let bytes = &self.input[self.at..end];
            self.at = end;
            return Some(Token::Bin(bytes));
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
    ColourTable,
    StyleSheet,
    FieldInstruction,
    ListLabel,
    Note,
    Picture,
    Title,
}

#[derive(Clone, Default)]
struct ParagraphProps {
    style: Option<i32>,
    outline: Option<u8>,
    /// The list (`\ls`) and the level in it (`\ilvl`).
    list: Option<(i32, u8)>,
    in_table: bool,
    align: Align,
    right_to_left: bool,
}

#[derive(Clone)]
struct State {
    dest: Dest,
    /// The next control word names a destination (`\*` came just before it).
    names_destination: bool,
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    mark: bool,
    sup: bool,
    sub: bool,
    hidden: bool,
    /// In half-points.
    size: u16,
    font: i32,
    colour: usize,
    chars_after_unicode: usize,
    chars_to_skip: usize,
    link: Option<String>,
    /// Word writes each picture twice; the second copy is not counted.
    repeated_picture: bool,
    running: bool,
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
            underline: false,
            mark: false,
            sup: false,
            sub: false,
            hidden: false,
            size: DEFAULT_SIZE,
            font: 0,
            colour: 0,
            chars_after_unicode: 1,
            chars_to_skip: 0,
            link: None,
            repeated_picture: false,
            running: false,
            style_being_defined: None,
            paragraph: ParagraphProps::default(),
        }
    }

    fn plain(&mut self) {
        self.bold = false;
        self.italic = false;
        self.strike = false;
        self.underline = false;
        self.mark = false;
        self.sup = false;
        self.sub = false;
        self.hidden = false;
        self.colour = 0;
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
    marks: Marks,
    start: u32,
}

/// A paragraph waiting to learn whether it is a heading, which depends on
/// the body size of the whole document.
struct RawParagraph {
    para: Para,
    smallest_size: u16,
    outline: Option<u8>,
    list: Option<ListMarker>,
}

enum Raw {
    Paragraph(RawParagraph),
    Table(Table),
    PageBreak,
}

#[derive(Clone, Copy, Default)]
struct CellFlags {
    merged_down_first: bool,
    merged_down: bool,
    merged_across_first: bool,
    merged_across: bool,
}

struct RawRow {
    cells: Vec<Vec<Block>>,
    /// The right edge of each cell (`\cellx`).
    edges: Vec<i64>,
    flags: Vec<CellFlags>,
    left: i64,
    header: bool,
}

/// What a `\pict` group has told so far.
#[derive(Default)]
struct Picture {
    kind: Option<bool>,
    named: &'static str,
    bytes: Vec<u8>,
    nibble: Option<u8>,
    goal: [Option<i32>; 2],
    pixels: [Option<i32>; 2],
    scale: [i32; 2],
}

struct Reader {
    stack: Vec<State>,
    too_deep: usize,
    ansi_code_page: u16,
    font_code_pages: HashMap<i32, u16>,
    font_names: HashMap<i32, String>,
    default_font: i32,
    font_being_defined: i32,
    colours: Vec<[u8; 3]>,
    colour_being_defined: [u8; 3],
    styles: HashMap<i32, StyleDef>,

    bytes: Vec<u8>,
    units: Vec<u16>,

    field_instruction: String,
    field_link: Option<String>,
    list_label: String,
    finished_label: Option<String>,

    parts: Parts,
    title: String,
    /// The paper's width and height, and its margins (top, right, bottom,
    /// left), in twips, as the file says them.
    paper: [Option<i32>; 2],
    margins: [Option<i32>; 4],
    note: Vec<Inline>,
    paragraph: Vec<Inline>,
    smallest_size: u16,
    picture: Picture,
    in_row: bool,
    row_header: bool,
    row_left: i64,
    pending_flags: CellFlags,
    cell: Vec<Block>,
    row: Vec<Vec<Block>>,
    edges: Vec<i64>,
    flags: Vec<CellFlags>,
    table: Vec<RawRow>,

    raw: Vec<Raw>,
    size_chars: HashMap<u16, usize>,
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
            font_names: HashMap::new(),
            default_font: 0,
            font_being_defined: 0,
            colours: Vec::new(),
            colour_being_defined: [0; 3],
            styles: HashMap::new(),
            bytes: Vec::new(),
            units: Vec::new(),
            field_instruction: String::new(),
            field_link: None,
            list_label: String::new(),
            finished_label: None,
            parts: Parts::default(),
            title: String::new(),
            paper: [None; 2],
            margins: [None; 4],
            note: Vec::new(),
            paragraph: Vec::new(),
            smallest_size: u16::MAX,
            picture: Picture::default(),
            in_row: false,
            row_header: false,
            row_left: 0,
            pending_flags: CellFlags::default(),
            cell: Vec::new(),
            row: Vec::new(),
            edges: Vec::new(),
            flags: Vec::new(),
            table: Vec::new(),
            raw: Vec::new(),
            size_chars: HashMap::new(),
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
            Token::Text(bytes) if self.dest() == Dest::Picture => {
                self.picture_hex(bytes);
                return;
            }
            Token::Bin(bytes) => {
                if self.dest() == Dest::Picture {
                    self.picture.bytes.extend_from_slice(bytes);
                }
                return;
            }
            Token::Text(bytes) if self.dest() == Dest::Skip => {
                self.parts.running |= self.state().running && !bytes.trim_ascii().is_empty();
                return;
            }
            Token::Byte(_) if self.dest() == Dest::Skip => return,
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
                let text = normalise(std::mem::take(&mut self.note));
                self.parts.add_note(vec![Block::Para(Para {
                    inlines: text,
                    ..Para::default()
                })]);
            }
            Dest::Picture => self.finish_picture(&closed),
            _ => {}
        }
    }

    fn word(&mut self, name: &str, param: Option<i32>) {
        self.count_left_out(name);
        if std::mem::take(&mut self.state().names_destination) {
            return self.extension_destination(name);
        }
        match self.dest() {
            // The title is the one thing in the information group that is kept.
            Dest::Skip if name == "title" => self.state().dest = Dest::Title,
            Dest::Skip | Dest::FieldInstruction | Dest::Title => {}
            Dest::FontTable => self.font_word(name, param),
            Dest::ColourTable => self.colour_word(name, param),
            Dest::StyleSheet => self.style_word(name, param),
            Dest::Picture => self.picture_word(name, param),
            Dest::Body | Dest::ListLabel | Dest::Note => self.body_word(name, param),
        }
    }

    fn count_left_out(&mut self, name: &str) {
        let kind = match name {
            "object" => "embedded object",
            "shptxt" => "text box",
            "mmath" | "moMath" => "equation",
            _ => return,
        };
        *self.parts.objects.entry(kind).or_default() += 1;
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

    fn colour_word(&mut self, name: &str, param: Option<i32>) {
        let value = param.unwrap_or(0).clamp(0, 255) as u8;
        match name {
            "red" => self.colour_being_defined[0] = value,
            "green" => self.colour_being_defined[1] = value,
            "blue" => self.colour_being_defined[2] = value,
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

    fn picture_word(&mut self, name: &str, param: Option<i32>) {
        let p = &mut self.picture;
        match name {
            "pngblip" => {
                p.kind = Some(true);
                p.named = "png";
            }
            "jpegblip" => {
                p.kind = Some(true);
                p.named = "jpg";
            }
            "emfblip" | "wmetafile" | "dibitmap" | "wbitmap" | "macpict" | "pmmetafile" => {
                p.kind = Some(false);
            }
            "picwgoal" => p.goal[0] = param,
            "pichgoal" => p.goal[1] = param,
            "picw" => p.pixels[0] = param,
            "pich" => p.pixels[1] = param,
            "picscalex" => p.scale[0] = param.unwrap_or(100),
            "picscaley" => p.scale[1] = param.unwrap_or(100),
            _ => {}
        }
    }

    /// The picture's data is written as hexadecimal digits.
    fn picture_hex(&mut self, text: &[u8]) {
        for b in text {
            let Some(d) = char::from(*b).to_digit(16) else {
                continue;
            };
            match self.picture.nibble.take() {
                Some(high) => self.picture.bytes.push(high * 16 + d as u8),
                None => self.picture.nibble = Some(d as u8),
            }
        }
    }

    fn finish_picture(&mut self, closed: &State) {
        let picture = std::mem::take(&mut self.picture);
        if closed.repeated_picture || self.dest() == Dest::Skip {
            return;
        }
        let points = |goal: Option<i32>, scale: i32| {
            goal.filter(|g| *g > 0)
                .map(|g| g as f32 / 20.0 * if scale > 0 { scale as f32 / 100.0 } else { 1.0 })
        };
        let size = points(picture.goal[0], picture.scale[0])
            .zip(points(picture.goal[1], picture.scale[1]))
            .map(|(w, h)| [w, h]);
        let supported = picture.kind != Some(false);
        let index = if supported {
            self.parts.add_picture(picture.bytes, "", "picture", size)
        } else {
            self.parts.dropped.push("picture".to_string());
            None
        };
        if let Some(index) = index {
            self.paragraph.push(Inline::Picture(index));
        }
    }

    fn body_word(&mut self, name: &str, param: Option<i32>) {
        let on = param != Some(0);
        if self.dest() == Dest::Note && matches!(name, "par" | "sect" | "page" | "line") {
            return self.emit(" ");
        }
        match name {
            "par" | "sect" => self.end_paragraph(),
            "page" => {
                self.end_paragraph();
                if !self.in_row {
                    self.raw.push(Raw::PageBreak);
                }
            }
            "line" => self.paragraph.push(Inline::Break),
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
                self.flags.clear();
                self.row_header = false;
                self.row_left = 0;
                self.pending_flags = CellFlags::default();
            }
            "trleft" => self.row_left = i64::from(param.unwrap_or(0)),
            "trhdr" => self.row_header = true,
            "clvmgf" => self.pending_flags.merged_down_first = true,
            "clvmrg" => self.pending_flags.merged_down = true,
            "clmgf" => self.pending_flags.merged_across_first = true,
            "clmrg" => self.pending_flags.merged_across = true,
            "cellx" => {
                self.edges.push(i64::from(param.unwrap_or(0)));
                self.flags.push(std::mem::take(&mut self.pending_flags));
            }
            "intbl" => self.state().paragraph.in_table = true,
            "pard" => self.state().paragraph = ParagraphProps::default(),
            "ql" => self.state().paragraph.align = Align::Start,
            "qc" => self.state().paragraph.align = Align::Centre,
            "qr" => self.state().paragraph.align = Align::End,
            "qj" => self.state().paragraph.align = Align::Justify,
            "rtlpar" => self.state().paragraph.right_to_left = true,
            "ltrpar" => self.state().paragraph.right_to_left = false,
            "plain" => self.state().plain(),
            "b" => self.state().bold = on,
            "i" => self.state().italic = on,
            "ul" | "uld" | "uldb" | "ulw" => self.state().underline = on,
            "ulnone" => self.state().underline = false,
            "strike" | "striked" => self.state().strike = on,
            "highlight" => self.state().mark = on && param.unwrap_or(0) > 0,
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
            "cf" => self.state().colour = param.unwrap_or(0).max(0) as usize,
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
            "paperw" => self.paper[0] = param,
            "paperh" => self.paper[1] = param,
            "margt" => self.margins[0] = param,
            "margr" => self.margins[1] = param,
            "margb" => self.margins[2] = param,
            "margl" => self.margins[3] = param,
            "deflang" => self.parts.language = param.and_then(language_tag),
            "ansicpg" => self.ansi_code_page = param.unwrap_or(1252).clamp(0, 65535) as u16,
            "mac" => self.ansi_code_page = 10000,
            "deff" => {
                self.default_font = param.unwrap_or(0);
                self.state().font = self.default_font;
            }
            "field" => self.field_link = None,
            "fldrslt" => {
                let link = self.field_link.clone();
                self.state().link = link;
            }
            "fldinst" => self.state().dest = Dest::FieldInstruction,
            "listtext" | "pntext" => self.state().dest = Dest::ListLabel,
            "fonttbl" => self.state().dest = Dest::FontTable,
            "colortbl" => {
                self.state().dest = Dest::ColourTable;
                self.colours.clear();
                self.colour_being_defined = [0; 3];
            }
            "stylesheet" => self.state().dest = Dest::StyleSheet,
            "pict" => {
                self.picture = Picture::default();
                self.state().dest = Dest::Picture;
            }
            "nonshppict" => {
                self.state().repeated_picture = true;
                self.state().dest = Dest::Skip;
            }
            "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl" | "footerr"
            | "footerf" => {
                self.state().dest = Dest::Skip;
                self.state().running = true;
            }
            "info" | "object" | "listtable" | "listoverridetable" | "revtbl" | "rsidtbl"
            | "generator" | "themedata" | "colorschememapping" | "latentstyles" | "datastore"
            | "xmlnstbl" | "background" | "shpinst" => self.state().dest = Dest::Skip,
            "footnote" => self.start_note(),
            _ => {}
        }
    }

    /// The text of a footnote goes to the document's notes; a mark in the
    /// paragraph points to it.
    fn start_note(&mut self) {
        let at = self.parts.notes.len();
        self.paragraph.push(Inline::Note(at));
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
            Dest::Note => {
                let style = self.style_now();
                push_text(&mut self.note, text, &style, None);
            }
            Dest::StyleSheet => self.emit_style_name(text),
            Dest::FontTable => {
                let id = self.font_being_defined;
                self.font_names
                    .entry(id)
                    .or_default()
                    .push_str(&text.replace(';', ""));
            }
            Dest::ColourTable => {
                for _ in text.matches(';') {
                    self.colours.push(self.colour_being_defined);
                    self.colour_being_defined = [0; 3];
                }
            }
            Dest::Title => self.title.push_str(text),
            Dest::Skip | Dest::Picture => {}
        }
    }

    /// What the text being written looks like.
    fn style_now(&self) -> Style {
        let state = self.stack.last().expect("the outermost group");
        let name = self.font_names.get(&state.font).map(|n| n.trim());
        let mono = name.is_some_and(|n| {
            let n = n.to_lowercase();
            n.contains("courier") || n.contains("mono") || n.contains("consolas")
        });
        let font = name
            .filter(|n| !n.is_empty() && !mono && state.font != self.default_font)
            .map(std::sync::Arc::<str>::from);
        let colour = (state.colour > 0)
            .then(|| self.colours.get(state.colour).copied())
            .flatten()
            .filter(|c| *c != [0, 0, 0]);
        Style {
            bold: state.bold,
            italic: state.italic,
            strike: state.strike,
            underline: state.underline,
            mark: state.mark,
            code: mono,
            shift: if state.sup {
                Shift::Super
            } else if state.sub {
                Shift::Sub
            } else {
                Shift::None
            },
            font,
            size: Some(f32::from(state.size) / 2.0),
            colour,
        }
    }

    fn emit_body(&mut self, text: &str) {
        let state = self.stack.last().expect("the outermost group");
        if state.hidden {
            if !text.trim().is_empty() {
                self.parts.hidden_text = true;
            }
            return;
        }
        let size = state.size;
        let link = state.link.clone();
        let style = self.style_now();
        if text.chars().any(|c| !c.is_whitespace()) {
            self.smallest_size = self.smallest_size.min(size);
            *self.size_chars.entry(size).or_default() += text.chars().count();
        }
        push_text(&mut self.paragraph, text, &style, link.as_deref());
    }

    fn emit_style_name(&mut self, text: &str) {
        if let Some(id) = self.state().style_being_defined {
            self.styles.entry(id).or_default().name.push_str(text);
        }
    }

    // ── Paragraphs and tables ──

    fn take_paragraph(&mut self) -> (Vec<Inline>, u16) {
        let inlines = normalise(std::mem::take(&mut self.paragraph));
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
        let para = Para {
            inlines,
            align: props.align,
            dir: if props.right_to_left {
                Dir::Rtl
            } else {
                Dir::Auto
            },
            ..Para::default()
        };
        if props.in_table || self.in_row {
            if !is_empty(&para.inlines) {
                self.cell.push(Block::Para(para));
            }
            return;
        }
        self.flush_table();
        if is_empty(&para.inlines) {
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
            para,
            smallest_size,
            outline,
            list,
        }));
    }

    fn end_cell(&mut self) {
        let (inlines, _) = self.take_paragraph();
        if !is_empty(&inlines) {
            self.cell.push(Block::Para(Para {
                inlines,
                ..Para::default()
            }));
        }
        self.row.push(std::mem::take(&mut self.cell));
    }

    fn end_row(&mut self) {
        if !self.cell.is_empty() || !self.paragraph.is_empty() {
            self.end_cell();
        }
        let cells = std::mem::take(&mut self.row);
        if !cells.is_empty() {
            self.table.push(RawRow {
                cells,
                edges: std::mem::take(&mut self.edges),
                flags: std::mem::take(&mut self.flags),
                left: self.row_left,
                header: self.row_header,
            });
        }
        self.in_row = false;
    }

    fn flush_table(&mut self) {
        if !self.table.is_empty() {
            let rows = std::mem::take(&mut self.table);
            if let Some(table) = build_table(rows) {
                self.raw.push(Raw::Table(table));
            }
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
        let body_points = f32::from(body_size) / 2.0;
        let mut items = Vec::new();
        for raw in self.raw {
            match raw {
                Raw::Table(table) => items.push(Item::Block(Block::Table(table))),
                Raw::PageBreak => items.push(Item::Block(Block::PageBreak)),
                Raw::Paragraph(p) => items.push(paragraph_item(p, body_size)),
            }
        }
        let mut blocks = group_lists(items);
        // Sizes are only kept where they differ from the body's.
        super::assemble::each_inline_mut(&mut blocks, &mut |inline| {
            if let Inline::Text { style, .. } = inline
                && style.size == Some(body_points)
            {
                style.size = None;
            }
        });
        for block in &mut blocks {
            if let Block::Heading { para, .. } = block {
                for inline in &mut para.inlines {
                    if let Inline::Text { style, .. } = inline {
                        style.size = None;
                    }
                }
            }
        }
        for note in &mut self.parts.notes {
            super::assemble::each_inline_mut(note, &mut |inline| {
                if let Inline::Text { style, .. } = inline {
                    style.size = None;
                }
            });
        }
        let (font, _) = drop_dominant(&mut blocks, &mut self.parts.notes);
        let own = self.font_names.get(&self.default_font);
        self.parts.body = Some(Body {
            font: font.or_else(|| own.map(|name| Arc::from(name.trim_end_matches(';').trim()))),
            size: body_points,
            space: [0.0; 2],
            line: 1.0,
            kern: false,
        });
        let title = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
        self.parts.title = (!title.is_empty()).then_some(title);
        if let [Some(width), Some(height)] = self.paper
            && width > 0
            && height > 0
        {
            // What the format says when it says nothing else.
            let margin =
                |at: usize, default: i32| self.margins[at].unwrap_or(default).max(0) as f32 / 20.0;
            self.parts.page = Some(PageBox {
                width: width as f32 / 20.0,
                height: height as f32 / 20.0,
                margins: [
                    margin(0, 1440),
                    margin(1, 1800),
                    margin(2, 1440),
                    margin(3, 1800),
                ],
            });
        }
        self.parts.report(report);
        self.parts.finish(blocks)
    }
}

/// A table from its rows, with the cells that span columns and rows made
/// into single cells.
fn build_table(rows: Vec<RawRow>) -> Option<Table> {
    const SAME_EDGE: i64 = 30;
    let mut grid: Vec<i64> = rows
        .iter()
        .flat_map(|r| r.edges.iter().copied().chain(std::iter::once(r.left)))
        .collect();
    grid.sort_unstable();
    grid.dedup_by(|a, b| (*a - *b).abs() < SAME_EDGE);
    let widths: Vec<f32> = grid
        .windows(2)
        .map(|w| (w[1] - w[0]) as f32 / 20.0)
        .collect();
    let widths = if widths.is_empty() || widths.iter().any(|w| *w <= 0.0) {
        Vec::new()
    } else {
        widths
    };
    let mut out: Vec<Vec<Cell>> = Vec::new();
    // For each grid column, the cell above that a merge down would extend.
    let mut above: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut header_rows = 0;
    let mut in_header = true;
    for row in rows {
        if in_header && row.header {
            header_rows += 1;
        } else {
            in_header = false;
        }
        let aligned = row.cells.len() == row.edges.len();
        let r = out.len();
        let mut cells: Vec<Cell> = Vec::new();
        let mut left = row.left;
        let mut column = grid
            .iter()
            .position(|g| (*g - row.left).abs() < SAME_EDGE)
            .unwrap_or(0);
        for (i, blocks) in row.cells.into_iter().enumerate() {
            let flags = row.flags.get(i).copied().unwrap_or_default();
            let across = if aligned {
                let right = row.edges[i];
                let n = grid
                    .iter()
                    .filter(|&&edge| edge > left + SAME_EDGE && edge <= right + SAME_EDGE)
                    .count();
                left = right;
                n.clamp(1, 64)
            } else {
                1
            };
            if flags.merged_across
                && !flags.merged_across_first
                && let Some(previous) = cells.last_mut()
            {
                previous.across += across as u32;
                column += across;
                continue;
            }
            if flags.merged_down
                && !flags.merged_down_first
                && let Some(&(from_row, from_cell)) = above.get(&column)
                && from_row < r
            {
                out[from_row][from_cell].down += 1;
                column += across;
                continue;
            }
            cells.push(Cell {
                blocks,
                across: across as u32,
                down: 1,
                fill: None,
            });
            above.insert(column, (r, cells.len() - 1));
            column += across;
        }
        out.push(cells);
    }
    out.retain(|r| !r.is_empty());
    (!out.is_empty()).then(|| Table {
        widths,
        header_rows: header_rows.min(out.len()),
        rows: out,
    })
}

/// The language Windows calls by number.
fn language_tag(id: i32) -> Option<String> {
    Some(
        match id {
            1033 => "en-US",
            2057 => "en-GB",
            3081 => "en-AU",
            1031 => "de-DE",
            1036 => "fr-FR",
            1034 | 3082 => "es-ES",
            1040 => "it-IT",
            1043 => "nl-NL",
            1049 => "ru-RU",
            1041 => "ja-JP",
            2052 => "zh-CN",
            1028 => "zh-TW",
            1042 => "ko-KR",
            1025 => "ar-SA",
            1037 => "he-IL",
            1046 => "pt-BR",
            2070 => "pt-PT",
            1045 => "pl-PL",
            1053 => "sv-SE",
            1038 => "hu-HU",
            1029 => "cs-CZ",
            1055 => "tr-TR",
            _ => return None,
        }
        .to_string(),
    )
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
    let roman = lettered
        && letters.len() > 1
        && letters
            .chars()
            .all(|c| "ivxlcdm".contains(c.to_ascii_lowercase()));
    let marks = if !digits.is_empty() {
        Marks::Decimal
    } else if roman && letters.chars().all(char::is_lowercase) {
        Marks::LowerRoman
    } else if roman {
        Marks::UpperRoman
    } else if lettered && letters.chars().all(char::is_uppercase) {
        Marks::UpperLetter
    } else if lettered {
        Marks::LowerLetter
    } else {
        Marks::Bullet
    };
    ListMarker {
        list,
        level,
        marks,
        start: digits.parse().unwrap_or(1),
    }
}

fn paragraph_item(p: RawParagraph, body_size: u16) -> Item {
    if let Some(level) = p.outline {
        return Item::Block(Block::Heading {
            level: (level + 1).min(6),
            para: p.para,
        });
    }
    if let Some(marker) = p.list {
        return Item::ListPara {
            list: marker.list.to_string(),
            level: marker.level,
            marks: marker.marks,
            start: marker.start,
            para: p.para,
        };
    }
    let short = p
        .para
        .inlines
        .iter()
        .map(|i| match i {
            Inline::Text { text, .. } => text.len(),
            _ => 0,
        })
        .sum::<usize>()
        < 200;
    // A paragraph with no text, such as a picture on its own, is no heading.
    let ratio = if p.smallest_size == u16::MAX {
        1.0
    } else {
        f32::from(p.smallest_size) / f32::from(body_size)
    };
    let level = match ratio {
        r if short && r >= 1.7 => Some(1),
        r if short && r >= 1.35 => Some(2),
        r if short && r >= 1.15 => Some(3),
        _ => None,
    };
    Item::Block(match level {
        Some(level) => Block::Heading {
            level,
            para: p.para,
        },
        None => Block::Para(p.para),
    })
}
