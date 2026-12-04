//! Лёгкая подсветка синтаксиса для панели diff.
//!
//! Без внешних зависимостей: язык определяется по расширению, а строки
//! разбираются небольшим построчным лексером. Задача — не точный разбор, а
//! аккуратная раскраска кода; спорные места остаются обычным текстом.

/// Вид подсвеченного фрагмента.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Syn {
    Plain,
    Keyword,
    Type,
    String,
    Number,
    Comment,
    Func,
    Attr,
    Tag,
    Operator,
    Var,
}

/// Фрагмент строки в байтовых индексах. Промежутки между фрагментами — обычный
/// текст.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub syn: Syn,
}

/// Язык (семейство правил) для файла.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    None,
    C,
    Cpp,
    CSharp,
    Java,
    JavaScript,
    TypeScript,
    Rust,
    Go,
    Swift,
    Kotlin,
    Dart,
    Scala,
    Php,
    Python,
    Ruby,
    Shell,
    PowerShell,
    Lua,
    Perl,
    Json,
    Yaml,
    Toml,
    Ini,
    Css,
    Scss,
    Html,
    Xml,
    Sql,
    Markdown,
}

/// Состояние между строками: незакрытые конструкции. Для diff'а состояний два
/// (старая и новая версия), поэтому `State` копируемый и маленький.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum State {
    #[default]
    Normal,
    BlockComment,
    TripleSingle,
    TripleDouble,
    Fence,
}

/// Язык по пути/имени файла. Расширение регистронезависимо.
pub fn lang_for(path: &str) -> Lang {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "makefile" | "gnumakefile" | "rakefile" => return Lang::Shell,
        "cmakelists.txt" | "dockerfile" | "containerfile" => return Lang::Shell,
        "gemfile" => return Lang::Ruby,
        _ => {}
    }
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "c" | "h" => Lang::C,
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "ino" => Lang::Cpp,
        "cs" => Lang::CSharp,
        "java" => Lang::Java,
        "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
        "ts" | "mts" | "cts" | "tsx" => Lang::TypeScript,
        "rs" => Lang::Rust,
        "go" => Lang::Go,
        "swift" => Lang::Swift,
        "kt" | "kts" => Lang::Kotlin,
        "dart" => Lang::Dart,
        "scala" | "sc" => Lang::Scala,
        "php" | "phtml" => Lang::Php,
        "py" | "pyw" | "pyi" => Lang::Python,
        "rb" | "rake" | "gemspec" => Lang::Ruby,
        "sh" | "bash" | "zsh" | "ksh" | "fish" => Lang::Shell,
        "ps1" | "psm1" | "psd1" => Lang::PowerShell,
        "lua" => Lang::Lua,
        "pl" | "pm" => Lang::Perl,
        "json" | "jsonc" | "json5" => Lang::Json,
        "yaml" | "yml" => Lang::Yaml,
        "toml" => Lang::Toml,
        "ini" | "cfg" | "conf" | "properties" | "env" | "editorconfig" => Lang::Ini,
        "css" => Lang::Css,
        "scss" | "sass" | "less" => Lang::Scss,
        "html" | "htm" | "xhtml" => Lang::Html,
        "xml" | "svg" | "xsd" | "xsl" | "xslt" | "csproj" | "vcxproj" | "props" | "targets" => {
            Lang::Xml
        }
        "sql" => Lang::Sql,
        "md" | "markdown" | "mdx" => Lang::Markdown,
        _ => Lang::None,
    }
}

/// Разобрать одну строку. `state` переносится между строками.
pub fn lex(lang: Lang, text: &str, state: &mut State) -> Vec<Span> {
    if lang == Lang::None || text.is_empty() {
        return Vec::new();
    }
    let mut lx = Lx {
        lang,
        src: text,
        b: text.as_bytes(),
        i: 0,
        out: Vec::new(),
        pending: None,
    };
    if !lx.resume(state) {
        return lx.out;
    }
    match lang {
        Lang::Html | Lang::Xml => lx.markup(state),
        Lang::Markdown => lx.markdown(state),
        Lang::Json => lx.json(state),
        Lang::Yaml => lx.yaml(),
        Lang::Toml | Lang::Ini => lx.keyval(),
        Lang::Css | Lang::Scss => lx.css(state),
        Lang::Sql => lx.sql(state),
        _ => lx.code(state),
    }
    lx.out
}

// ---------------------------------------------------------------------------
// Лексер
// ---------------------------------------------------------------------------

struct Lx<'a> {
    lang: Lang,
    src: &'a str,
    b: &'a [u8],
    i: usize,
    out: Vec<Span>,
    /// Имя, объявленное после `fn`/`class`/…, рисуем как функцию/тип.
    pending: Option<Syn>,
}

impl<'a> Lx<'a> {
    fn push(&mut self, start: usize, end: usize, syn: Syn) {
        if end <= start || syn == Syn::Plain {
            return;
        }
        if let Some(last) = self.out.last_mut() {
            if last.syn == syn && last.end as usize == start {
                last.end = end as u32;
                return;
            }
        }
        self.out.push(Span { start: start as u32, end: end as u32, syn });
    }

    fn starts(&self, at: usize, pat: &str) -> bool {
        self.b.get(at..).is_some_and(|s| s.starts_with(pat.as_bytes()))
    }

    fn find_from(&self, at: usize, pat: &str) -> Option<usize> {
        self.src.get(at..).and_then(|s| s.find(pat)).map(|p| at + p)
    }

    fn is_ident_start(b: u8) -> bool {
        b == b'_' || b.is_ascii_alphabetic() || b >= 0x80
    }

    fn is_ident(b: u8) -> bool {
        b == b'_' || b.is_ascii_alphanumeric() || b >= 0x80
    }

    fn ident_end(&self, mut i: usize) -> usize {
        while i < self.b.len() && Self::is_ident(self.b[i]) {
            i += 1;
        }
        i
    }

    fn next_nonspace(&self, mut i: usize) -> Option<u8> {
        while i < self.b.len() {
            if !matches!(self.b[i], b' ' | b'\t') {
                return Some(self.b[i]);
            }
            i += 1;
        }
        None
    }

    fn at_line_head(&self, i: usize) -> bool {
        self.b[..i].iter().all(|&c| c == b' ' || c == b'\t')
    }

    fn line_comment(&mut self, at: usize, prefix: &str) -> bool {
        if self.starts(at, prefix) {
            let end = self.src.len();
            self.push(at, end, Syn::Comment);
            self.i = end;
            true
        } else {
            false
        }
    }

    fn scan_string(&self, start: usize, quote: u8, escapes: bool) -> usize {
        let n = self.b.len();
        let mut i = start + 1;
        while i < n {
            let c = self.b[i];
            if escapes && c == b'\\' {
                i += 2;
                continue;
            }
            if c == quote {
                return i + 1;
            }
            i += 1;
        }
        n
    }

    /// Строка SQL: `''` внутри — экранированная кавычка.
    fn scan_sql_string(&self, start: usize, quote: u8) -> usize {
        let n = self.b.len();
        let mut i = start + 1;
        while i < n {
            if self.b[i] == quote {
                if i + 1 < n && self.b[i + 1] == quote {
                    i += 2;
                    continue;
                }
                return i + 1;
            }
            i += 1;
        }
        n
    }

    /// Начать/продолжить многострочную конструкцию с прошлой строки.
    fn resume(&mut self, state: &mut State) -> bool {
        match *state {
            State::Normal | State::Fence => true,
            State::BlockComment => {
                let close = match self.lang {
                    Lang::Html | Lang::Xml => "-->",
                    Lang::PowerShell => "#>",
                    Lang::Lua => "]]",
                    _ => "*/",
                };
                let n = self.src.len();
                if let Some(p) = self.find_from(self.i, close) {
                    let end = p + close.len();
                    self.push(self.i, end, Syn::Comment);
                    self.i = end;
                    *state = State::Normal;
                    true
                } else {
                    self.push(self.i, n, Syn::Comment);
                    self.i = n;
                    false
                }
            }
            State::TripleSingle | State::TripleDouble => {
                let close = if *state == State::TripleSingle { "'''" } else { "\"\"\"" };
                let n = self.src.len();
                if let Some(p) = self.find_from(self.i, close) {
                    let end = p + close.len();
                    self.push(self.i, end, Syn::String);
                    self.i = end;
                    *state = State::Normal;
                    true
                } else {
                    self.push(self.i, n, Syn::String);
                    self.i = n;
                    false
                }
            }
        }
    }

    /// Комментарии, общие для си-подобных языков и скриптов.
    fn try_comment(&mut self, state: &mut State) -> bool {
        let i = self.i;
        let block = match self.lang {
            Lang::C | Lang::Cpp | Lang::CSharp | Lang::Java | Lang::JavaScript | Lang::TypeScript
            | Lang::Rust | Lang::Go | Lang::Swift | Lang::Kotlin | Lang::Dart | Lang::Scala
            | Lang::Php | Lang::Css | Lang::Scss | Lang::Sql => Some(("/*", "*/")),
            Lang::Lua if self.starts(i, "--[[") => Some(("--[[", "]]")),
            Lang::PowerShell if self.starts(i, "<#") => Some(("<#", "#>")),
            _ => None,
        };
        if let Some((open, close)) = block {
            if self.starts(i, open) {
                if let Some(p) = self.find_from(i + open.len(), close) {
                    let end = p + close.len();
                    self.push(i, end, Syn::Comment);
                    self.i = end;
                } else {
                    let end = self.src.len();
                    self.push(i, end, Syn::Comment);
                    self.i = end;
                    *state = State::BlockComment;
                }
                return true;
            }
        }

        let prefix = match self.lang {
            Lang::C | Lang::Cpp | Lang::CSharp | Lang::Java | Lang::JavaScript | Lang::TypeScript
            | Lang::Rust | Lang::Go | Lang::Swift | Lang::Kotlin | Lang::Dart | Lang::Scala
            | Lang::Php => Some("//"),
            Lang::Scss => Some("//"),
            Lang::Sql | Lang::Lua => Some("--"),
            Lang::Python | Lang::Ruby | Lang::Shell | Lang::PowerShell | Lang::Perl
            | Lang::Yaml | Lang::Toml | Lang::Ini => Some("#"),
            _ => None,
        };
        if let Some(p) = prefix {
            if self.starts(i, p) {
                // В YAML «#» — комментарий только в начале слова.
                if self.lang == Lang::Yaml && i > 0 && !matches!(self.b[i - 1], b' ' | b'\t') {
                    return false;
                }
                return self.line_comment(i, p);
            }
        }
        false
    }

    fn scan_number(&mut self, start: usize) {
        let n = self.b.len();
        let mut i = start;
        if i < n && matches!(self.b[i], b'+' | b'-') {
            i += 1;
        }
        let mut dot = false;
        while i < n {
            let c = self.b[i];
            if c.is_ascii_alphanumeric() || c == b'_' {
                i += 1;
            } else if c == b'.' {
                if dot || (i + 1 < n && self.b[i + 1] == b'.') {
                    break;
                }
                dot = true;
                i += 1;
            } else if (c == b'+' || c == b'-')
                && i > start
                && matches!(self.b[i - 1], b'e' | b'E')
            {
                i += 1;
            } else {
                break;
            }
        }
        self.push(start, i, Syn::Number);
        self.i = i;
    }

    fn scan_var(&mut self) {
        let i = self.i;
        let n = self.b.len();
        let mut j = i + 1;
        if j < n && self.b[j] == b'{' {
            j += 1;
            while j < n && self.b[j] != b'}' {
                j += 1;
            }
            if j < n {
                j += 1;
            }
        } else if j < n && self.b[j] == b'(' {
            // $() / $((...))
            let mut depth = 0;
            while j < n {
                match self.b[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth <= 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
        } else {
            while j < n && Self::is_ident(self.b[j]) {
                j += 1;
            }
        }
        if j > i + 1 {
            self.push(i, j, Syn::Var);
            self.i = j;
        } else {
            self.i += 1;
        }
    }

    /// Необработанный Rust-литерал `r"…"`, `r#"…"#`, `br#"…"#`.
    fn rust_raw_end(&self, at: usize) -> Option<usize> {
        let n = self.b.len();
        let mut j = at;
        if self.b[j] == b'b' {
            j += 1;
        }
        if j >= n || self.b[j] != b'r' {
            return None;
        }
        j += 1;
        let mut hashes = 0;
        while j < n && self.b[j] == b'#' {
            hashes += 1;
            j += 1;
        }
        if j >= n || self.b[j] != b'"' {
            return None;
        }
        let mut k = j + 1;
        while k < n {
            if self.b[k] == b'"' {
                let mut h = 0;
                while h < hashes && k + 1 + h < n && self.b[k + 1 + h] == b'#' {
                    h += 1;
                }
                if h == hashes {
                    return Some(k + 1 + hashes);
                }
            }
            k += 1;
        }
        Some(n)
    }

    /// Атрибут Rust `#[…]`: считаем вложенные скобки, чтобы не оборвать на `]`
    /// внутри вложенного атрибута.
    fn rust_attribute_end(&self, at: usize) -> usize {
        let n = self.b.len();
        let mut j = at;
        let mut depth = 0i32;
        while j < n {
            match self.b[j] {
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        return j + 1;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        n
    }

    fn identifier(&mut self) {
        let i = self.i;
        let end = self.ident_end(i);
        let word = &self.src[i..end];

        // Префикс Python-строк: f"…", rb'…'.
        if self.lang == Lang::Python
            && matches!(word, "f" | "r" | "b" | "u" | "fr" | "rf" | "br" | "rb")
            && self.b.get(end).is_some_and(|&c| c == b'"' || c == b'\'')
        {
            let quote = self.b[end];
            let triple = self
                .b
                .get(end..)
                .is_some_and(|s| s.starts_with(&[quote, quote, quote][..]));
            // Тройные кавычки (в том числе с префиксом) обрабатывает основной цикл.
            if !triple {
                let e = self.scan_string(end, quote, true);
                self.push(i, e, Syn::String);
                self.i = e;
                return;
            }
        }

        let next = self.next_nonspace(end);
        let declared = self.pending.take();
        let syn = if let Some(s) = declared {
            s
        } else {
            let base = classify(self.lang, word);
            if base == Syn::Plain && next == Some(b'(') {
                Syn::Func
            } else {
                base
            }
        };
        self.push(i, end, syn);
        if matches!(word, "fn" | "def" | "function" | "func" | "sub" | "macro" | "macro_rules") {
            self.pending = Some(Syn::Func);
        } else if matches!(
            word,
            "class" | "struct" | "enum" | "trait" | "impl" | "interface" | "type" | "module"
                | "mod" | "namespace" | "record"
        ) {
            self.pending = Some(Syn::Type);
        }
        self.i = end;
    }

    /// Обычный код: строки, числа, идентификаторы, комментарии.
    fn code(&mut self, state: &mut State) {
        while self.i < self.b.len() {
            let i = self.i;
            let c = self.b[i];

            if c == b' ' || c == b'\t' {
                self.i += 1;
                continue;
            }
            if self.try_comment(state) {
                continue;
            }

            if (self.lang == Lang::Php
                || self.lang == Lang::Shell
                || self.lang == Lang::PowerShell
                || self.lang == Lang::Perl)
                && c == b'$'
            {
                self.scan_var();
                continue;
            }
            if self.lang == Lang::PowerShell
                && c == b'-'
                && self
                    .next_nonspace(i + 1)
                    .is_some_and(Lx::is_ident_start)
                && (i == 0 || matches!(self.b[i - 1], b' ' | b'\t'))
            {
                let mut j = i + 1;
                while j < self.b.len() && (Lx::is_ident(self.b[j]) || self.b[j] == b'-') {
                    j += 1;
                }
                self.push(i, j, Syn::Attr);
                self.i = j;
                continue;
            }

            if self.lang == Lang::Rust {
                if c == b'#' && self.b.get(i + 1) == Some(&b'[') {
                    let end = self.rust_attribute_end(i);
                    self.push(i, end, Syn::Attr);
                    self.i = end;
                    continue;
                }
                if (c == b'r' || c == b'b') && (c == b'r' || self.b.get(i + 1) == Some(&b'r')) {
                    if let Some(end) = self.rust_raw_end(i) {
                        self.push(i, end, Syn::String);
                        self.i = end;
                        continue;
                    }
                }
            }

            if matches!(self.lang, Lang::C | Lang::Cpp) && c == b'#' && self.at_line_head(i) {
                let end = self.ident_end(i + 1);
                self.push(i, end, Syn::Attr);
                self.i = end;
                // #include <stdio.h> — имя в угловых скобках как строка
                if self.lang != Lang::None && self.src[i..end].ends_with("include") {
                    let mut j = end;
                    while j < self.b.len() && matches!(self.b[j], b' ' | b'\t') {
                        j += 1;
                    }
                    if self.b.get(j) == Some(&b'<') {
                        if let Some(close) = self.src[j..].find('>') {
                            let e = j + close + 1;
                            self.push(j, e, Syn::String);
                            self.i = e;
                        }
                    }
                }
                continue;
            }

            if (c == b'"' || c == b'\'') && c.is_ascii() {
                if self.lang == Lang::Python && self.starts(i, "\"\"\"") {
                    let end = self.find_from(i + 3, "\"\"\"");
                    match end {
                        Some(p) => {
                            let e = p + 3;
                            self.push(i, e, Syn::String);
                            self.i = e;
                        }
                        None => {
                            self.push(i, self.src.len(), Syn::String);
                            self.i = self.src.len();
                            *state = State::TripleDouble;
                        }
                    }
                    continue;
                }
                if self.lang == Lang::Python && self.starts(i, "'''") {
                    let end = self.find_from(i + 3, "'''");
                    match end {
                        Some(p) => {
                            let e = p + 3;
                            self.push(i, e, Syn::String);
                            self.i = e;
                        }
                        None => {
                            self.push(i, self.src.len(), Syn::String);
                            self.i = self.src.len();
                            *state = State::TripleSingle;
                        }
                    }
                    continue;
                }
                let escapes = !(self.lang == Lang::Shell && c == b'\'');
                let end = self.scan_string(i, c, escapes);
                self.push(i, end, Syn::String);
                self.i = end;
                continue;
            }

            if c == b'`'
                && matches!(
                    self.lang,
                    Lang::JavaScript
                        | Lang::TypeScript
                        | Lang::Go
                        | Lang::Shell
                        | Lang::PowerShell
                )
            {
                let escapes = self.lang != Lang::Go;
                let end = self.scan_string(i, b'`', escapes);
                self.push(i, end, Syn::String);
                self.i = end;
                continue;
            }

            if c.is_ascii_digit() {
                self.scan_number(i);
                continue;
            }

            if Lx::is_ident_start(c) {
                self.identifier();
                continue;
            }

            // Операторы — только одиночные символы, чтобы не раздувать вывод.
            if matches!(
                c,
                b'+' | b'-' | b'*' | b'/' | b'%' | b'=' | b'!' | b'<' | b'>' | b'&' | b'|'
            ) {
                self.push(i, i + 1, Syn::Operator);
            }
            self.i += 1;
        }
    }

    fn json(&mut self, state: &mut State) {
        while self.i < self.b.len() {
            let i = self.i;
            let c = self.b[i];
            if c == b' ' || c == b'\t' || c == b',' || c == b':' || c == b'{' || c == b'}'
                || c == b'[' || c == b']'
            {
                self.i += 1;
                continue;
            }
            if self.starts(i, "//") {
                self.line_comment(i, "//");
                continue;
            }
            if self.starts(i, "/*") {
                if let Some(p) = self.find_from(i + 2, "*/") {
                    let e = p + 2;
                    self.push(i, e, Syn::Comment);
                    self.i = e;
                } else {
                    self.push(i, self.src.len(), Syn::Comment);
                    self.i = self.src.len();
                    *state = State::BlockComment;
                }
                continue;
            }
            if c == b'"' {
                let e = self.scan_string(i, b'"', true);
                let mut j = e;
                while j < self.b.len() && matches!(self.b[j], b' ' | b'\t') {
                    j += 1;
                }
                let syn = if self.b.get(j) == Some(&b':') { Syn::Attr } else { Syn::String };
                self.push(i, e, syn);
                self.i = e;
                continue;
            }
            if c.is_ascii_digit() || (c == b'-' && self.b.get(i + 1).is_some_and(u8::is_ascii_digit))
            {
                self.scan_number(i);
                continue;
            }
            if Lx::is_ident_start(c) {
                let end = self.ident_end(i);
                let word = &self.src[i..end];
                if matches!(word, "true" | "false" | "null") {
                    self.push(i, end, Syn::Keyword);
                }
                self.i = end;
                continue;
            }
            self.i += 1;
        }
    }

    fn yaml(&mut self) {
        while self.i < self.b.len() {
            let i = self.i;
            let c = self.b[i];
            if c == b' ' || c == b'\t' {
                self.i += 1;
                continue;
            }
            if c == b'#' {
                self.line_comment(i, "#");
                continue;
            }
            if c == b'-' && self.b.get(i + 1).is_some_and(|&b| b == b' ' || b == b'\t') {
                self.push(i, i + 1, Syn::Operator);
                self.i += 1;
                continue;
            }
            if self.at_line_head(i) {
                // ключ "key:" / "key :" — до двоеточия
                if let Some(colon) = self.src[i..].find(':') {
                    let abs = i + colon;
                    let after = self.b.get(abs + 1);
                    if after.is_none() || after == Some(&b' ') || after == Some(&b'\t') {
                        let mut key_end = abs;
                        while key_end > i && matches!(self.b[key_end - 1], b' ' | b'\t') {
                            key_end -= 1;
                        }
                        if key_end > i {
                            self.push(i, key_end, Syn::Attr);
                            self.i = abs;
                            continue;
                        }
                    }
                }
            }
            if c == b'"' || c == b'\'' {
                let e = self.scan_string(i, c, c == b'"');
                self.push(i, e, Syn::String);
                self.i = e;
                continue;
            }
            if c.is_ascii_digit()
                || (matches!(c, b'-' | b'+') && self.b.get(i + 1).is_some_and(u8::is_ascii_digit))
            {
                self.scan_number(i);
                continue;
            }
            if Lx::is_ident_start(c) {
                let end = self.ident_end(i);
                let word = &self.src[i..end];
                if matches!(
                    word.to_ascii_lowercase().as_str(),
                    "true" | "false" | "null" | "yes" | "no" | "on" | "off"
                ) {
                    self.push(i, end, Syn::Keyword);
                }
                self.i = end;
                continue;
            }
            self.i += 1;
        }
    }

    /// TOML/INI: секции, ключи, строки.
    fn keyval(&mut self) {
        while self.i < self.b.len() {
            let i = self.i;
            let c = self.b[i];
            if c == b' ' || c == b'\t' {
                self.i += 1;
                continue;
            }
            if c == b'#' || (self.lang == Lang::Ini && c == b';') {
                self.line_comment(i, if c == b'#' { "#" } else { ";" });
                continue;
            }
            if c == b'[' {
                if let Some(p) = self.src[i..].find(']') {
                    let e = i + p + 1;
                    self.push(i, e, Syn::Tag);
                    self.i = e;
                    continue;
                }
            }
            if self.at_line_head(i) {
                if let Some(eq) = self.src[i..].find('=') {
                    let abs = i + eq;
                    let mut key_end = abs;
                    while key_end > i && matches!(self.b[key_end - 1], b' ' | b'\t') {
                        key_end -= 1;
                    }
                    if key_end > i {
                        self.push(i, key_end, Syn::Attr);
                        self.i = abs;
                        continue;
                    }
                }
            }
            if c == b'"' || c == b'\'' {
                let e = self.scan_string(i, c, c == b'"');
                self.push(i, e, Syn::String);
                self.i = e;
                continue;
            }
            if c.is_ascii_digit() {
                self.scan_number(i);
                continue;
            }
            if Lx::is_ident_start(c) {
                let end = self.ident_end(i);
                let word = &self.src[i..end];
                if matches!(word, "true" | "false") {
                    self.push(i, end, Syn::Keyword);
                }
                self.i = end;
                continue;
            }
            self.i += 1;
        }
    }

    fn css(&mut self, state: &mut State) {
        while self.i < self.b.len() {
            let i = self.i;
            let c = self.b[i];
            if c == b' ' || c == b'\t' {
                self.i += 1;
                continue;
            }
            if c == b'/' && self.starts(i, "/*") {
                if let Some(p) = self.find_from(i + 2, "*/") {
                    let e = p + 2;
                    self.push(i, e, Syn::Comment);
                    self.i = e;
                } else {
                    self.push(i, self.src.len(), Syn::Comment);
                    self.i = self.src.len();
                    *state = State::BlockComment;
                }
                continue;
            }
            if self.lang == Lang::Scss && self.starts(i, "//") {
                self.line_comment(i, "//");
                continue;
            }
            if c == b'"' || c == b'\'' {
                let e = self.scan_string(i, c, true);
                self.push(i, e, Syn::String);
                self.i = e;
                continue;
            }
            if c == b'@' {
                let end = self.ident_end(i + 1);
                self.push(i, end, Syn::Keyword);
                self.i = end;
                continue;
            }
            if c == b'!' {
                let end = self.ident_end(i + 1);
                if self.src[i..end].eq_ignore_ascii_case("!important") {
                    self.push(i, end, Syn::Keyword);
                    self.i = end;
                    continue;
                }
            }
            if c == b'#' {
                let end = self.ident_end(i + 1);
                let word = &self.src[i..end];
                let hex = word.len() > 1 && word[1..].chars().all(|ch| ch.is_ascii_hexdigit());
                if hex && matches!(word.len(), 4 | 5 | 7 | 9) {
                    self.push(i, end, Syn::Number);
                } else {
                    self.push(i, end, Syn::Tag);
                }
                self.i = end;
                continue;
            }
            if c.is_ascii_digit()
                || (c == b'.' && self.b.get(i + 1).is_some_and(u8::is_ascii_digit))
            {
                let start = i;
                let mut j = i;
                while j < self.b.len()
                    && (self.b[j].is_ascii_alphanumeric()
                        || matches!(self.b[j], b'.' | b'%' | b'+' | b'-'))
                {
                    j += 1;
                }
                self.push(start, j, Syn::Number);
                self.i = j;
                continue;
            }
            if Lx::is_ident_start(c) || c == b'-' {
                let end = self.ident_end(i + if c == b'-' { 1 } else { 0 });
                let next = self.next_nonspace(end);
                let syn = match next {
                    Some(b':') => Syn::Attr,
                    Some(b'(') => Syn::Func,
                    _ => Syn::Plain,
                };
                self.push(i, end, syn);
                self.i = end;
                continue;
            }
            self.i += 1;
        }
    }

    fn sql(&mut self, state: &mut State) {
        while self.i < self.b.len() {
            let i = self.i;
            let c = self.b[i];
            if c == b' ' || c == b'\t' {
                self.i += 1;
                continue;
            }
            if self.try_comment(state) {
                continue;
            }
            if c == b'\'' {
                let e = self.scan_sql_string(i, b'\'');
                self.push(i, e, Syn::String);
                self.i = e;
                continue;
            }
            if c == b'"' {
                let e = self.scan_sql_string(i, b'"');
                self.push(i, e, Syn::Attr);
                self.i = e;
                continue;
            }
            if c.is_ascii_digit() {
                self.scan_number(i);
                continue;
            }
            if Lx::is_ident_start(c) {
                let end = self.ident_end(i);
                let word = &self.src[i..end];
                if SQL_KW.iter().any(|k| k.eq_ignore_ascii_case(word)) {
                    self.push(i, end, Syn::Keyword);
                } else if TYPE_KW.iter().any(|k| k.eq_ignore_ascii_case(word)) {
                    self.push(i, end, Syn::Type);
                }
                self.i = end;
                continue;
            }
            self.i += 1;
        }
    }

    fn markup(&mut self, state: &mut State) {
        while self.i < self.b.len() {
            let i = self.i;
            let c = self.b[i];
            if c == b'<' {
                if self.starts(i, "<!--") {
                    if let Some(p) = self.find_from(i + 4, "-->") {
                        let e = p + 3;
                        self.push(i, e, Syn::Comment);
                        self.i = e;
                    } else {
                        self.push(i, self.src.len(), Syn::Comment);
                        self.i = self.src.len();
                        *state = State::BlockComment;
                    }
                    continue;
                }
                let mut j = i + 1;
                if self.b.get(j) == Some(&b'!') || self.b.get(j) == Some(&b'?') {
                    if let Some(p) = self.src[j..].find('>') {
                        let e = j + p + 1;
                        self.push(i, e, Syn::Attr);
                        self.i = e;
                    } else {
                        self.i = self.src.len();
                    }
                    continue;
                }
                if self.b.get(j) == Some(&b'/') {
                    j += 1;
                }
                let tag_start = j;
                while j < self.b.len()
                    && (Lx::is_ident(self.b[j]) || matches!(self.b[j], b':' | b'-'))
                {
                    j += 1;
                }
                self.push(tag_start, j, Syn::Tag);
                while j < self.b.len() && self.b[j] != b'>' {
                    let b = self.b[j];
                    if b == b'"' || b == b'\'' {
                        let e = self.scan_string(j, b, false);
                        self.push(j, e, Syn::String);
                        j = e;
                    } else if Lx::is_ident_start(b) {
                        let e = self.ident_end(j);
                        self.push(j, e, Syn::Attr);
                        j = e;
                    } else {
                        j += 1;
                    }
                }
                if j < self.b.len() {
                    j += 1;
                }
                self.i = j;
                continue;
            }
            if c == b'&' {
                if let Some(p) = self.src[i..].find(';') {
                    if p <= 10 {
                        let e = i + p + 1;
                        self.push(i, e, Syn::Operator);
                        self.i = e;
                        continue;
                    }
                }
            }
            self.i += 1;
        }
    }

    fn markdown(&mut self, state: &mut State) {
        let line = self.src;
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let rest = &line[indent..];
        let fence = rest.starts_with("```") || rest.starts_with("~~~");
        if fence {
            self.push(0, line.len(), Syn::Comment);
            *state = if *state == State::Fence { State::Normal } else { State::Fence };
            return;
        }
        if *state == State::Fence {
            return;
        }
        if rest.starts_with('#') {
            self.push(indent, line.len(), Syn::Keyword);
            return;
        }
        if rest.starts_with('>') {
            self.push(indent, indent + 1, Syn::Operator);
        }
        if (rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ "))
            && rest.len() > 1
        {
            self.push(indent, indent + 1, Syn::Operator);
        }
        while self.i < self.b.len() {
            let i = self.i;
            let c = self.b[i];
            if c == b'`' {
                if let Some(p) = self.find_from(i + 1, "`") {
                    let e = p + 1;
                    self.push(i, e, Syn::String);
                    self.i = e;
                } else {
                    self.i += 1;
                }
                continue;
            }
            if c == b'[' {
                if let Some(close) = self.src[i..].find(']') {
                    let close = i + close;
                    if self.b.get(close + 1) == Some(&b'(') {
                        if let Some(paren) = self.src[close + 1..].find(')') {
                            let e = close + 1 + paren + 1;
                            self.push(i, e, Syn::Attr);
                            self.i = e;
                            continue;
                        }
                    }
                }
                self.i += 1;
                continue;
            }
            if c == b'<' {
                if let Some(p) = self.src[i..].find('>') {
                    if p < 80 {
                        let e = i + p + 1;
                        self.push(i, e, Syn::Tag);
                        self.i = e;
                        continue;
                    }
                }
            }
            if c == b'*' || c == b'_' || c == b'~' {
                self.push(i, i + 1, Syn::Operator);
            }
            self.i += 1;
        }
    }
}

// ---------------------------------------------------------------------------
// Ключевые слова
// ---------------------------------------------------------------------------

fn classify(lang: Lang, word: &str) -> Syn {
    if TYPE_KW.contains(&word) {
        return Syn::Type;
    }
    if is_keyword(lang, word) {
        return Syn::Keyword;
    }
    Syn::Plain
}

fn is_keyword(lang: Lang, word: &str) -> bool {
    match lang {
        Lang::Python => PY_KW.contains(&word),
        Lang::Rust => RUST_KW.contains(&word),
        Lang::Shell => SHELL_KW.contains(&word),
        Lang::PowerShell => PS_KW.iter().any(|k| k.eq_ignore_ascii_case(word)),
        Lang::Ruby => RUBY_KW.contains(&word),
        Lang::Lua => LUA_KW.contains(&word),
        Lang::Perl => PERL_KW.contains(&word),
        Lang::Json => matches!(word, "true" | "false" | "null"),
        Lang::Yaml => matches!(
            word.to_ascii_lowercase().as_str(),
            "true" | "false" | "null" | "yes" | "no" | "on" | "off"
        ),
        Lang::Toml => matches!(word, "true" | "false"),
        Lang::Ini | Lang::Css | Lang::Scss | Lang::Html | Lang::Xml | Lang::Markdown => false,
        Lang::Sql => SQL_KW.iter().any(|k| k.eq_ignore_ascii_case(word)),
        Lang::None => false,
        _ => CODE_KW.contains(&word),
    }
}

const CODE_KW: &[&str] = &[
    "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue",
    "return", "goto", "try", "catch", "finally", "throw", "throws", "new", "delete", "this",
    "super", "base", "self", "Self", "class", "struct", "enum", "interface", "trait", "impl",
    "fn", "func", "function", "def", "sub", "lambda", "public", "private", "protected",
    "internal", "static", "final", "const", "constexpr", "let", "var", "mut", "extern",
    "unsafe", "async", "await", "yield", "in", "of", "is", "as", "typeof", "instanceof",
    "sizeof", "namespace", "using", "template", "typename", "operator", "virtual", "override",
    "abstract", "sealed", "where", "match", "loop", "move", "ref", "pub", "crate", "mod", "use",
    "package", "import", "export", "defer", "go", "select", "chan", "type", "typedef",
    "volatile", "inline", "register", "signed", "unsigned", "auto", "decltype", "noexcept",
    "alignas", "alignof", "thread_local", "restrict", "friend", "explicit", "record",
    "readonly", "get", "set", "params", "out", "true", "false", "null", "nullptr", "nil",
    "None", "undefined",
];

const TYPE_KW: &[&str] = &[
    "void", "int", "char", "short", "long", "float", "double", "bool", "boolean", "byte",
    "string", "str", "unsigned", "signed", "size_t", "ssize_t", "usize", "isize", "u8", "u16",
    "u32", "u64", "u128", "i8", "i16", "i32", "i64", "i128", "f32", "f64", "uint", "uint8",
    "uint16", "uint32", "uint64", "int8", "int16", "int32", "int64", "intptr_t", "uintptr_t",
    "any", "Any", "String", "Vec", "Option", "Result", "Box", "HashMap", "HashSet", "BTreeMap",
    "List", "Dict", "Map", "Set", "number", "Number", "object", "Object", "unknown", "never",
    "DWORD", "WORD", "BYTE", "BOOL", "LONG", "ULONG", "HWND", "HANDLE", "LPVOID", "UINT",
    "WPARAM", "LPARAM", "LRESULT", "HRESULT",
];

const PY_KW: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
    "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
    "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return",
    "try", "while", "with", "yield", "match", "case",
];

const RUST_KW: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
    "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
    "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
    "true", "type", "unsafe", "use", "where", "while", "yield", "macro_rules",
];

const SHELL_KW: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "in", "select", "function", "time", "coproc", "export", "local", "readonly", "declare",
    "typeset", "unset", "set", "shift", "source", "return", "exit", "break", "continue", "read",
    "cd", "test", "printf", "eval", "exec", "trap", "wait", "alias", "unalias", "true", "false",
];

const PS_KW: &[&str] = &[
    "begin", "break", "catch", "class", "continue", "data", "do", "dynamicparam", "else",
    "elseif", "end", "enum", "exit", "filter", "finally", "for", "foreach", "from", "function",
    "if", "in", "param", "process", "return", "switch", "throw", "trap", "try", "until",
    "using", "var", "while", "workflow",
];

const RUBY_KW: &[&str] = &[
    "BEGIN", "END", "alias", "and", "begin", "break", "case", "class", "def", "defined?",
    "do", "else", "elsif", "end", "ensure", "false", "for", "if", "in", "module", "next",
    "nil", "not", "or", "redo", "rescue", "retry", "return", "self", "super", "then", "true",
    "undef", "unless", "until", "when", "while", "yield", "require", "require_relative",
    "attr_accessor", "attr_reader", "attr_writer", "include", "extend", "prepend",
];

const LUA_KW: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if",
    "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

const PERL_KW: &[&str] = &[
    "my", "our", "local", "sub", "if", "elsif", "else", "unless", "while", "until", "for",
    "foreach", "do", "last", "next", "redo", "return", "use", "package", "require", "print",
    "say", "die", "warn", "eval", "and", "or", "not", "eq", "ne", "lt", "gt", "le", "ge",
    "defined", "undef", "ref", "bless", "wantarray",
];

const SQL_KW: &[&str] = &[
    "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create",
    "table", "alter", "drop", "index", "view", "join", "left", "right", "inner", "outer",
    "full", "cross", "on", "group", "by", "order", "having", "limit", "offset", "union", "all",
    "distinct", "as", "and", "or", "not", "null", "is", "in", "exists", "between", "like",
    "case", "when", "then", "else", "end", "primary", "key", "foreign", "references",
    "constraint", "unique", "default", "check", "cascade", "begin", "commit", "rollback",
    "transaction", "grant", "revoke", "with", "recursive", "over", "partition", "window",
    "asc", "desc", "count", "sum", "avg", "min", "max", "coalesce", "cast", "using", "if",
    "returning", "conflict", "do", "nothing", "excluded", "integer", "varchar", "text", "char",
    "boolean", "date", "timestamp", "numeric", "decimal", "real", "serial", "bigint",
    "smallint", "uuid", "json", "jsonb",
];
