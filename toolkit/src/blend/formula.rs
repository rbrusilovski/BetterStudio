//! Which of a driver's formulas Blender works out by itself. It gives every other one to Python, even
//! when a file's scripts are off, and only keeps that Python from using most names. So a formula is
//! handed on only if Blender's own reader takes it.
//!
//! This is that reader, without the arithmetic: `BLI_expr_pylike_parse` in Blender 5.2 and 5.3. It
//! must never take more than Blender does. A test in `core/tests/mesh_inspect.rs` compares the two.

/// Whether Blender works out `expression` by itself, in a driver whose variables have these names. An
/// empty one is 0.
pub(super) fn is_simple(expression: &[u8], variables: &[Vec<u8>]) -> bool {
    let mut reader = Reader {
        left: expression,
        token: Token::End,
        variables,
    };
    let is_whole = |reader: &mut Reader<'_>| {
        reader.next()?;
        reader.choice()?;
        (reader.token == Token::End).then_some(())
    };
    expression.is_empty() || is_whole(&mut reader).is_some()
}

/// The functions that take a fixed number of values, with that number.
const FUNCTIONS: &[(&[u8], usize)] = &[
    (b"radians", 1),
    (b"degrees", 1),
    (b"abs", 1),
    (b"fabs", 1),
    (b"floor", 1),
    (b"ceil", 1),
    (b"trunc", 1),
    (b"round", 1),
    (b"int", 1),
    (b"sin", 1),
    (b"cos", 1),
    (b"tan", 1),
    (b"asin", 1),
    (b"acos", 1),
    (b"atan", 1),
    (b"atan2", 2),
    (b"exp", 1),
    (b"log", 1),
    (b"log", 2),
    (b"sqrt", 1),
    (b"pow", 2),
    (b"fmod", 2),
    (b"lerp", 3),
    (b"clamp", 1),
    (b"clamp", 3),
    (b"smoothstep", 3),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    End,
    Number,
    /// `==`, `!=`, `<=`, `>=`, `<` or `>`.
    Compares,
    /// Any other sign.
    Sign(u8),
    /// A word, which can be one with a meaning of its own, such as `if`.
    Word(&'a [u8]),
}

/// Each of its steps gives `None` if Blender doesn't take what is there.
struct Reader<'a> {
    left: &'a [u8],
    token: Token<'a>,
    variables: &'a [Vec<u8>],
}

impl<'a> Reader<'a> {
    /// Takes the first `count` bytes.
    fn take(&mut self, count: usize) -> &'a [u8] {
        let (taken, left) = self.left.split_at(count);
        self.left = left;
        taken
    }

    fn take_while(&mut self, is_part: impl Fn(&u8) -> bool) -> &'a [u8] {
        let count = self.left.iter().take_while(|byte| is_part(byte)).count();
        self.take(count)
    }

    /// Reads the next token.
    fn next(&mut self) -> Option<()> {
        self.take_while(|byte| b" \t\n\x0b\x0c\r".contains(byte));
        self.token = match *self.left {
            [] => Token::End,
            [b'0'..=b'9', ..] | [b'.', b'0'..=b'9', ..] => self.number()?,
            [b'=' | b'!' | b'<' | b'>', b'=', ..] => {
                self.take(2);
                Token::Compares
            }
            [b'<' | b'>', ..] => {
                self.take(1);
                Token::Compares
            }
            [b'a'..=b'z' | b'A'..=b'Z' | b'_', ..] => {
                Token::Word(self.take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_'))
            }
            [sign, ..] => {
                self.take(1);
                Token::Sign(sign)
            }
        };
        Some(())
    }

    fn number(&mut self) -> Option<Token<'a>> {
        let whole = self.take_while(u8::is_ascii_digit);
        let mut is_whole = true;
        if self.left.starts_with(b".") {
            is_whole = false;
            self.take(1);
            self.take_while(u8::is_ascii_digit);
        }
        if let [b'e' | b'E', ..] = self.left {
            is_whole = false;
            self.take(1);
            if let [b'+' | b'-', ..] = self.left {
                self.take(1);
            }
            if self.take_while(u8::is_ascii_digit).is_empty() {
                return None;
            }
        }
        // In C, 010 is 8.
        let is_octal = is_whole && whole.starts_with(b"0") && whole.iter().any(|b| *b != b'0');
        (!is_octal).then_some(Token::Number)
    }

    /// `a if b else c`, or less.
    fn choice(&mut self) -> Option<()> {
        self.either()?;
        if self.token == Token::Word(b"if") {
            self.next()?;
            self.either()?;
            if self.token != Token::Word(b"else") {
                return None;
            }
            self.next()?;
            self.choice()?;
        }
        Some(())
    }

    fn either(&mut self) -> Option<()> {
        self.both()?;
        while self.token == Token::Word(b"or") {
            self.next()?;
            self.both()?;
        }
        Some(())
    }

    fn both(&mut self) -> Option<()> {
        self.not()?;
        while self.token == Token::Word(b"and") {
            self.next()?;
            self.not()?;
        }
        Some(())
    }

    fn not(&mut self) -> Option<()> {
        while self.token == Token::Word(b"not") {
            self.next()?;
        }
        self.sum()?;
        while self.token == Token::Compares {
            self.next()?;
            self.sum()?;
        }
        Some(())
    }

    /// Sums and products, which only differ in what is worked out first.
    fn sum(&mut self) -> Option<()> {
        self.one()?;
        while let Token::Sign(b'+' | b'-' | b'*' | b'/') = self.token {
            self.next()?;
            self.one()?;
        }
        Some(())
    }

    fn one(&mut self) -> Option<()> {
        while let Token::Sign(b'+' | b'-') = self.token {
            self.next()?;
        }
        match self.token {
            Token::Number => self.next(),
            Token::Sign(b'(') => {
                self.next()?;
                self.choice()?;
                self.closes()
            }
            Token::Word(word) => self.word(word),
            _ => None,
        }
    }

    fn closes(&mut self) -> Option<()> {
        if self.token != Token::Sign(b')') {
            return None;
        }
        self.next()
    }

    fn word(&mut self, word: &[u8]) -> Option<()> {
        // These can't be a variable's name.
        if [&b"and"[..], b"or", b"not", b"if", b"else"].contains(&word) {
            return None;
        }
        let is_variable = word == b"frame" || self.variables.iter().any(|name| name == word);
        if is_variable || [&b"pi"[..], b"True", b"False"].contains(&word) {
            return self.next();
        }
        let takes_any = word == b"min" || word == b"max";
        if !takes_any && !FUNCTIONS.iter().any(|(name, _)| *name == word) {
            return None;
        }
        self.next()?;
        if self.token != Token::Sign(b'(') {
            return None;
        }
        let mut count = 0;
        while count == 0 || self.token == Token::Sign(b',') {
            self.next()?;
            self.choice()?;
            count += 1;
        }
        if !takes_any && !FUNCTIONS.contains(&(word, count)) {
            return None;
        }
        self.closes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_blender_works_out_by_itself_is_simple() {
        let variables = [b"var".to_vec(), b"len".to_vec(), b"a_1".to_vec()];
        let simple = [
            "",
            "frame",
            "2 * a_1 + .5",
            "min(var, 3.) if a_1 >= 2 else -var",
            "sin(frame)/1.5e3",
            " var*2 + 1 ",
            "-(-var)",
            "+-1",
            "1.",
            ".5",
            "1e3",
            "1.5E-3",
            "00",
            "0.10",
            "max(frame,3)",
            "min(1)",
            "max(1, 2, 3, 4)",
            "log(2)",
            "log(2, 3)",
            "clamp(var)",
            "clamp(var, 0, 1)",
            "1 if var > 2 else 3 if var else 4",
            "0 < var <= 3 != 4 == 5",
            "not not var and 1 or 0",
            "pi * True - False",
            "smoothstep(0,1,var)",
            "len",
            "(1)",
            "var\t+\n1",
            "1 if (2) else 3",
            "abs(-1 if var else 1)",
        ];
        for one in simple {
            assert!(is_simple(one.as_bytes(), &variables), "{one}");
        }
        let python = [
            " ",
            "open('x', 'w')",
            "x[0]",
            "(lambda: 1)()",
            "f\"{var}\"",
            "var:=1",
            "1.__class__",
            "frame % 24",
            "var ** 2",
            "var // 2",
            "len((1,2,3))*2",
            "wig(frame)",
            "other",
            "float(1)",
            "1 +",
            "(1",
            "1)",
            "1 2",
            "010",
            "1e",
            "1_000",
            "0x10",
            "1j",
            "[1]",
            "'a'",
            "var.x",
            "max()",
            "max(1,)",
            "log()",
            "log(1,2,3)",
            "atan2(1)",
            "abs",
            "abs 1",
            "var(1)",
            "1 if 2",
            "if 1 else 2",
            "else",
            "var = 1",
            "var == ",
            "! var",
            "lambda: 1",
            "1,2",
            "var;1",
            "~1",
            "1 & 1",
            "1 | 1",
            "1 ^ 1",
            "1 << 1",
            "1 <> 1",
            "\u{e9}",
            "True()",
            "self",
            "bpy.data",
            "__import__('os')",
            "2 not in 3",
            "not",
            "1 not 2",
            "var is 1",
            "1..real",
        ];
        for one in python {
            assert!(!is_simple(one.as_bytes(), &variables), "{one}");
        }
    }
}
