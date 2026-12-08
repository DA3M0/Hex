use crate::error::Error;

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Ident(String),
    Symbol(String),
    VReg(String),
    Int(i64),
    Float(f64),
    Str(String),
    Newline,
    Punct(String),
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
}

impl Token {
    pub fn text(&self) -> String {
        match &self.kind {
            TokenKind::Ident(s) => s.clone(),
            TokenKind::Symbol(s) => format!("@{s}"),
            TokenKind::VReg(s) => format!("%{s}"),
            TokenKind::Int(v) => v.to_string(),
            TokenKind::Float(v) => v.to_string(),
            TokenKind::Str(s) => format!("{s:?}"),
            TokenKind::Newline => "\\n".to_string(),
            TokenKind::Punct(s) => s.clone(),
            TokenKind::Eof => "<eof>".to_string(),
        }
    }
}

pub fn tokenize(src: &str) -> Result<Vec<Token>, Error> {
    let chars: Vec<char> = src.chars().collect();
    let lexer = Lexer { chars, pos: 0, line: 1, col: 1 };
    lexer.run()
}

struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize,
}

impl Lexer {
    fn run(mut self) -> Result<Vec<Token>, Error> {
        let mut tokens = Vec::new();

        while !self.at_end() {
            let c = self.peek();

            if c == '\n' || c == '\r' {
                self.consume_newline();
                self.push_newline(&mut tokens);
                continue;
            }

            if c.is_whitespace() {
                self.advance();
                continue;
            }

            if c == '/' && self.peek2() == Some('/') {
                while !self.at_end() && self.peek() != '\n' && self.peek() != '\r' {
                    self.advance();
                }
                continue;
            }

            if c == '/' && self.peek2() == Some('*') {
                self.advance();
                self.advance();
                while !self.at_end() {
                    if self.peek() == '*' && self.peek2() == Some('/') {
                        self.advance();
                        self.advance();
                        break;
                    }
                    if self.peek() == '\n' || self.peek() == '\r' {
                        self.consume_newline();
                    } else {
                        self.advance();
                    }
                }
                continue;
            }

            if c == '\\' {
                self.advance();
                while !self.at_end() && self.peek().is_whitespace() {
                    if self.peek() == '\n' || self.peek() == '\r' {
                        self.consume_newline();
                    } else {
                        self.advance();
                    }
                }
                continue;
            }

            if c == '@' {
                self.advance();
                let name = self.read_ident()?;
                tokens.push(self.make_token(TokenKind::Symbol(name)));
                continue;
            }

            if c == '%' && self.peek2().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false) {
                self.advance();
                let name = self.read_ident()?;
                tokens.push(self.make_token(TokenKind::VReg(name)));
                continue;
            }

            if c.is_ascii_digit() {
                self.read_number(&mut tokens)?;
                continue;
            }

            if c == '"' {
                let s = self.read_string('"')?;
                tokens.push(self.make_token(TokenKind::Str(s)));
                continue;
            }

            if c == '\'' {
                let s = self.read_string('\'')?;
                if s.chars().count() != 1 {
                    return Err(self.error_here("invalid character literal"));
                }
                tokens.push(self.make_token(TokenKind::Str(s)));
                continue;
            }

            if c.is_ascii_alphabetic() || c == '_' {
                let name = self.read_ident()?;
                tokens.push(self.make_token(TokenKind::Ident(name)));
                continue;
            }

            if let Some(tok) = self.read_punct() {
                tokens.push(tok);
                continue;
            }

            return Err(self.error_here(&format!("unexpected character `{c}`")));
        }

        tokens.push(Token { kind: TokenKind::Eof, line: self.line, col: self.col });
        Ok(tokens)
    }

    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> char {
        self.chars[self.pos]
    }

    fn peek2(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }

    fn peek3(&self) -> Option<char> {
        self.chars.get(self.pos + 2).copied()
    }

    fn advance(&mut self) {
        if self.at_end() {
            return;
        }
        let c = self.chars[self.pos];
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
    }

    fn consume_newline(&mut self) {
        if self.peek() == '\r' {
            self.advance();
            if !self.at_end() && self.peek() == '\n' {
                self.advance();
            }
        } else {
            self.advance();
        }
    }

    fn push_newline(&mut self, tokens: &mut Vec<Token>) {
        if tokens.last().map(|t| t.kind == TokenKind::Newline).unwrap_or(false) {
            return;
        }
        tokens.push(Token { kind: TokenKind::Newline, line: self.line, col: self.col });
    }

    fn make_token(&self, kind: TokenKind) -> Token {
        Token { kind, line: self.line, col: self.col }
    }

    fn read_ident(&mut self) -> Result<String, Error> {
        let mut out = String::new();

        while !self.at_end() {
            let c = self.peek();
            if c.is_ascii_alphanumeric() || c == '_' {
                out.push(c);
                self.advance();
            } else {
                break;
            }
        }

        if out.is_empty() {
            return Err(self.error_here("expected identifier"));
        }

        Ok(out)
    }

    fn read_number(&mut self, tokens: &mut Vec<Token>) -> Result<(), Error> {
        if self.peek() == '0' && matches!(self.peek2(), Some('x' | 'X' | 'b' | 'B' | 'o' | 'O')) {
            let radix = match self.peek2().unwrap().to_ascii_lowercase() {
                'x' => 16,
                'b' => 2,
                'o' => 8,
                _ => unreachable!(),
            };
            self.advance();
            self.advance();

            let mut digits = String::new();
            while !self.at_end() {
                let c = self.peek();
                if c.is_ascii_alphanumeric() || c == '_' {
                    if c != '_' {
                        digits.push(c);
                    }
                    self.advance();
                } else {
                    break;
                }
            }

            let value = i64::from_str_radix(&digits, radix).map_err(|_| {
                self.error_here("invalid integer literal")
            })?;

            tokens.push(self.make_token(TokenKind::Int(value)));
            return Ok(());
        }

        let mut raw = String::new();
        let mut is_float = false;

        while !self.at_end() {
            let c = self.peek();
            if c.is_ascii_digit() || c == '_' {
                if c != '_' {
                    raw.push(c);
                }
                self.advance();
            } else if c == '.' && self.peek2().map(|x| x.is_ascii_digit()).unwrap_or(false) {
                is_float = true;
                raw.push(c);
                self.advance();
            } else if (c == 'e' || c == 'E') && !is_float {
                is_float = true;
                raw.push(c);
                self.advance();
                if self.peek() == '+' || self.peek() == '-' {
                    raw.push(self.peek());
                    self.advance();
                }
            } else {
                break;
            }
        }

        if is_float {
            let value = raw.parse::<f64>().map_err(|_| {
                self.error_here("invalid float literal")
            })?;
            tokens.push(self.make_token(TokenKind::Float(value)));
        } else {
            let value = raw.parse::<i64>().map_err(|_| {
                self.error_here("invalid integer literal")
            })?;
            tokens.push(self.make_token(TokenKind::Int(value)));
        }

        Ok(())
    }

    fn read_string(&mut self, quote: char) -> Result<String, Error> {
        self.advance();
        let mut out = String::new();

        while !self.at_end() {
            let c = self.peek();

            if c == quote {
                self.advance();
                return Ok(out);
            }

            if c == '\\' {
                self.advance();
                let esc = self.peek();
                match esc {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '0' => out.push('\0'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    _ => return Err(self.error_here("unsupported escape sequence")),
                }
                self.advance();
                continue;
            }

            if c == '\n' || c == '\r' {
                return Err(self.error_here("unterminated string literal"));
            }

            out.push(c);
            self.advance();
        }

        Err(self.error_here("unterminated string literal"))
    }

    fn read_punct(&mut self) -> Option<Token> {
        const PUNCTS: &[&str] = &[
            "->", "==", "!=", "<=", ">=", "<<", ">>", "&&", "||", "..=", "..",
            "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
            "{", "}", "(", ")", "[", "]", ",", ":", ";", "=", "<", ">", "+",
            "-", "*", "/", "%", "&", "|", "^", "~", "!", ".", "#", "?",
        ];

        for p in PUNCTS {
            let pchars: Vec<char> = p.chars().collect();
            if self.chars.len() >= self.pos + pchars.len()
                && self.chars[self.pos..self.pos + pchars.len()] == pchars[..]
            {
                for _ in 0..pchars.len() {
                    self.advance();
                }
                return Some(self.make_token(TokenKind::Punct(p.to_string())));
            }
        }

        None
    }

    fn error_here(&self, msg: &str) -> Error {
        Error::new(msg).with_position(self.line, self.col)
    }
}
