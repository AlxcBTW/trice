//! The formulas Trice writes: arithmetic on the cells of one sheet and six
//! functions over ranges, and nothing else, so no formula Trice writes can
//! reach outside the workbook (ADR 0045). Trice works out each value itself,
//! so the file shows the result at once, also to programs that read the
//! values a spreadsheet saved rather than work them out.

use super::table::{Cell, MOST_COLUMNS, MOST_ROWS, column_name, column_number, number};

/// The most characters a formula may have.
const MOST_TEXT: usize = 1_000;

/// How deep brackets and functions may nest.
const MOST_DEPTH: usize = 32;

/// The most cells one formula reads.
const MOST_READ: u64 = 5_000_000;

/// What a formula may hold, to say so when it holds something else.
pub(crate) const HOLDS: &str = "A formula Trice writes holds numbers, cells such as D2, \
ranges such as D2:D11, + - * / and brackets, and the functions SUM, AVERAGE, MIN, MAX, COUNT \
and ROUND, on the cells of the sheet it is in";

/// What a cell holds, as a formula reads it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Input {
    Number(f64),
    Bool(bool),
    Text,
    Empty,
    /// Something a formula cannot count with, such as an error; says why.
    Unknown(String),
}

/// A formula, read from what the model wrote.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Formula(Expr);

/// A cell in a formula; a fixed row or column stays when it is filled.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ref {
    cell: Cell,
    row_fixed: bool,
    column_fixed: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Number(f64),
    Ref(Ref),
    Neg(Box<Expr>),
    Binary(Box<Expr>, Operator, Box<Expr>),
    Call(Function, Vec<Arg>),
    /// Brackets, kept so the formula reads back as it was written.
    Group(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Arg {
    Range(Ref, Ref),
    Expr(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Operator {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Function {
    Sum,
    Average,
    Min,
    Max,
    Count,
    Round,
}

impl Function {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "SUM" => Self::Sum,
            "AVERAGE" => Self::Average,
            "MIN" => Self::Min,
            "MAX" => Self::Max,
            "COUNT" => Self::Count,
            "ROUND" => Self::Round,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Sum => "SUM",
            Self::Average => "AVERAGE",
            Self::Min => "MIN",
            Self::Max => "MAX",
            Self::Count => "COUNT",
            Self::Round => "ROUND",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Colon,
    Comma,
    Open,
    Close,
    Operator(Operator),
}

impl Formula {
    /// The formula `text`, such as "=SUM(D2:D11)"; the `=` may be left out.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let text = text.strip_prefix('=').unwrap_or(text);
        if text.chars().count() > MOST_TEXT {
            return Err(format!("a formula has at most {MOST_TEXT} characters."));
        }
        let tokens = tokens(text)?;
        if tokens.is_empty() {
            return Err("the formula is empty.".into());
        }
        let mut parser = Parser {
            tokens: &tokens,
            at: 0,
            depth: 0,
        };
        let expr = parser.expr()?;
        match parser.tokens.get(parser.at) {
            None => Ok(Self(expr)),
            Some(Token::Colon) => Err(format!(
                "a range such as D2:D11 goes inside SUM, AVERAGE, MIN, MAX or COUNT. {HOLDS}."
            )),
            Some(_) => Err(format!(
                "{text:?} is not a formula Trice can read. {HOLDS}."
            )),
        }
    }

    /// The formula as the file holds it, without the `=`.
    pub(crate) fn text(&self) -> String {
        let mut out = String::new();
        write(&self.0, &mut out);
        out
    }

    /// The formula filled `rows` down and `columns` across, as a
    /// spreadsheet fills it: every cell moves but a fixed row or column.
    pub(crate) fn moved(&self, rows: u32, columns: u32) -> Result<Self, String> {
        let mut expr = self.0.clone();
        let mut fault = None;
        each_ref(&mut expr, &mut |r| {
            let row = match r.row_fixed {
                true => Some(r.cell.row),
                false => r.cell.row.checked_add(rows).filter(|row| *row <= MOST_ROWS),
            };
            let column = match r.column_fixed {
                true => Some(r.cell.column),
                false => r
                    .cell
                    .column
                    .checked_add(columns)
                    .filter(|column| *column < MOST_COLUMNS),
            };
            match (row, column) {
                (Some(row), Some(column)) => r.cell = Cell { row, column },
                _ => fault = Some("filled that far it would refer past the end of the sheet."),
            }
        });
        match fault {
            Some(fault) => Err(fault.into()),
            None => Ok(Self(expr)),
        }
    }

    /// Whether the formula reads `cell`, directly or in a range.
    pub(crate) fn reads(&self, cell: Cell) -> bool {
        reads(&self.0, cell)
    }

    /// What the formula comes to, reading each cell with `read`. Cells past
    /// `used`, the last row and column that hold anything, are empty.
    pub(crate) fn value(
        &self,
        read: &dyn Fn(Cell) -> Input,
        used: Option<(u32, u32)>,
    ) -> Result<f64, String> {
        let mut budget = MOST_READ;
        let value = eval(&self.0, read, used, &mut budget)?;
        match value.is_finite() {
            true => Ok(value),
            false => Err("it comes to a number too large for a spreadsheet.".into()),
        }
    }
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let single = match c {
            ':' => Some(Token::Colon),
            ',' => Some(Token::Comma),
            '(' => Some(Token::Open),
            ')' => Some(Token::Close),
            '+' => Some(Token::Operator(Operator::Add)),
            '-' => Some(Token::Operator(Operator::Sub)),
            '*' => Some(Token::Operator(Operator::Mul)),
            '/' => Some(Token::Operator(Operator::Div)),
            _ => None,
        };
        if let Some(token) = single {
            out.push(token);
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                let mut j = i + 1;
                if j < chars.len() && matches!(chars[j], '+' | '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let literal: String = chars[start..i].iter().collect();
            let value = literal
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("{literal:?} is not a number."))?;
            out.push(Token::Number(value));
            continue;
        }
        if c.is_ascii_alphabetic() || c == '$' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '$') {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            out.push(Token::Name(name.to_ascii_uppercase()));
            continue;
        }
        return Err(match c {
            '"' => format!("a formula Trice writes holds no text. {HOLDS}."),
            '!' | '[' | ']' | '\'' => format!(
                "a formula Trice writes reads only the sheet it is in, never another sheet or \
                 file. {HOLDS}."
            ),
            _ => format!("{c:?} cannot be in a formula Trice writes. {HOLDS}."),
        });
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<&Token> {
        let token = self.tokens.get(self.at);
        self.at += 1;
        token
    }

    fn deeper(&mut self) -> Result<(), String> {
        self.depth += 1;
        match self.depth > MOST_DEPTH {
            true => Err(format!("a formula nests at most {MOST_DEPTH} deep.")),
            false => Ok(()),
        }
    }

    fn expr(&mut self) -> Result<Expr, String> {
        let mut left = self.term()?;
        while let Some(Token::Operator(op @ (Operator::Add | Operator::Sub))) = self.peek() {
            let op = *op;
            self.at += 1;
            let right = self.term()?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        while let Some(Token::Operator(op @ (Operator::Mul | Operator::Div))) = self.peek() {
            let op = *op;
            self.at += 1;
            let right = self.unary()?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(Token::Operator(Operator::Sub)) => {
                self.at += 1;
                self.deeper()?;
                let inner = self.unary()?;
                self.depth -= 1;
                Ok(Expr::Neg(Box::new(inner)))
            }
            Some(Token::Operator(Operator::Add)) => {
                self.at += 1;
                self.unary()
            }
            _ => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<Expr, String> {
        match self.next().cloned() {
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Open) => {
                self.deeper()?;
                let inner = self.expr()?;
                self.depth -= 1;
                match self.next() {
                    Some(Token::Close) => Ok(Expr::Group(Box::new(inner))),
                    _ => Err("a bracket is not closed.".into()),
                }
            }
            Some(Token::Name(name)) if self.peek() == Some(&Token::Open) => {
                let function = Function::named(&name)
                    .ok_or_else(|| format!("{name} is not a function Trice writes. {HOLDS}."))?;
                self.at += 1;
                self.deeper()?;
                let args = self.args(function)?;
                self.depth -= 1;
                Ok(Expr::Call(function, args))
            }
            Some(Token::Name(name)) => reference(&name)
                .map(Expr::Ref)
                .ok_or_else(|| format!("{name} is not a cell such as D2 or $D$2. {HOLDS}.")),
            Some(Token::Close) => Err("a bracket closes that was not opened.".into()),
            None => Err("the formula ends too early.".into()),
            Some(_) => Err(format!("the formula is not complete. {HOLDS}.")),
        }
    }

    fn args(&mut self, function: Function) -> Result<Vec<Arg>, String> {
        let name = function.name();
        let mut args = Vec::new();
        if self.peek() == Some(&Token::Close) {
            return Err(format!("{name} needs something to work on."));
        }
        loop {
            let range = match (self.peek(), self.tokens.get(self.at + 1)) {
                (Some(Token::Name(from)), Some(Token::Colon)) => Some(from.clone()),
                _ => None,
            };
            match range {
                Some(from) => {
                    self.at += 2;
                    const RANGE: &str =
                        "a range is two cells, such as D2:D11, not a whole column or row.";
                    let to = match self.next() {
                        Some(Token::Name(to)) => to.clone(),
                        _ => return Err(RANGE.into()),
                    };
                    let (Some(from), Some(to)) = (reference(&from), reference(&to)) else {
                        return Err(RANGE.into());
                    };
                    args.push(Arg::Range(from, to));
                }
                None => args.push(Arg::Expr(self.expr()?)),
            }
            match self.next() {
                Some(Token::Comma) => continue,
                Some(Token::Close) => break,
                _ => return Err(format!("{name}( is not closed.")),
            }
        }
        if args.len() > 255 {
            return Err(format!("{name} takes at most 255 things."));
        }
        if function == Function::Round {
            let plain = args.iter().all(|a| matches!(a, Arg::Expr(_)));
            if args.len() != 2 || !plain {
                return Err(
                    "ROUND takes a number and how many digits to keep, such as ROUND(D12/3,2)."
                        .into(),
                );
            }
        }
        Ok(args)
    }
}

/// The cell `name` names, such as D2 or $D$2.
fn reference(name: &str) -> Option<Ref> {
    let column_fixed = name.starts_with('$');
    let rest = name.strip_prefix('$').unwrap_or(name);
    let letters = rest.chars().take_while(char::is_ascii_alphabetic).count();
    let (column, rest) = rest.split_at(letters);
    let row_fixed = rest.starts_with('$');
    let digits = rest.strip_prefix('$').unwrap_or(rest);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.starts_with('0') {
        return None;
    }
    let column = column_number(column)?;
    let row = digits
        .parse::<u32>()
        .ok()
        .filter(|row| (1..=MOST_ROWS).contains(row))?;
    Some(Ref {
        cell: Cell { row, column },
        row_fixed,
        column_fixed,
    })
}

fn write_ref(r: &Ref, out: &mut String) {
    if r.column_fixed {
        out.push('$');
    }
    out.push_str(&column_name(r.cell.column));
    if r.row_fixed {
        out.push('$');
    }
    out.push_str(&r.cell.row.to_string());
}

fn write(expr: &Expr, out: &mut String) {
    match expr {
        Expr::Number(n) => out.push_str(&number(*n)),
        Expr::Ref(r) => write_ref(r, out),
        Expr::Neg(inner) => {
            out.push('-');
            write(inner, out);
        }
        Expr::Binary(left, op, right) => {
            write(left, out);
            out.push(match op {
                Operator::Add => '+',
                Operator::Sub => '-',
                Operator::Mul => '*',
                Operator::Div => '/',
            });
            write(right, out);
        }
        Expr::Call(function, args) => {
            out.push_str(function.name());
            out.push('(');
            for (n, arg) in args.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                match arg {
                    Arg::Range(from, to) => {
                        write_ref(from, out);
                        out.push(':');
                        write_ref(to, out);
                    }
                    Arg::Expr(expr) => write(expr, out),
                }
            }
            out.push(')');
        }
        Expr::Group(inner) => {
            out.push('(');
            write(inner, out);
            out.push(')');
        }
    }
}

fn each_ref(expr: &mut Expr, f: &mut dyn FnMut(&mut Ref)) {
    match expr {
        Expr::Number(_) => {}
        Expr::Ref(r) => f(r),
        Expr::Neg(inner) | Expr::Group(inner) => each_ref(inner, f),
        Expr::Binary(left, _, right) => {
            each_ref(left, f);
            each_ref(right, f);
        }
        Expr::Call(_, args) => {
            for arg in args {
                match arg {
                    Arg::Range(from, to) => {
                        f(from);
                        f(to);
                    }
                    Arg::Expr(expr) => each_ref(expr, f),
                }
            }
        }
    }
}

/// The rows and columns a range covers, first to last.
fn span(from: &Ref, to: &Ref) -> ((u32, u32), (u32, u32)) {
    let rows = (
        from.cell.row.min(to.cell.row),
        from.cell.row.max(to.cell.row),
    );
    let columns = (
        from.cell.column.min(to.cell.column),
        from.cell.column.max(to.cell.column),
    );
    (rows, columns)
}

fn reads(expr: &Expr, cell: Cell) -> bool {
    match expr {
        Expr::Number(_) => false,
        Expr::Ref(r) => r.cell == cell,
        Expr::Neg(inner) | Expr::Group(inner) => reads(inner, cell),
        Expr::Binary(left, _, right) => reads(left, cell) || reads(right, cell),
        Expr::Call(_, args) => args.iter().any(|arg| match arg {
            Arg::Range(from, to) => {
                let ((top, bottom), (left, right)) = span(from, to);
                (top..=bottom).contains(&cell.row) && (left..=right).contains(&cell.column)
            }
            Arg::Expr(expr) => reads(expr, cell),
        }),
    }
}

/// A cell's value where the formula counts with it.
fn counted(read: &dyn Fn(Cell) -> Input, cell: Cell) -> Result<f64, String> {
    match read(cell) {
        Input::Number(n) => Ok(n),
        Input::Bool(b) => Ok(f64::from(u8::from(b))),
        Input::Empty => Ok(0.0),
        Input::Text => Err(format!(
            "{} holds text, which a formula cannot count with.",
            cell.name()
        )),
        Input::Unknown(why) => Err(why),
    }
}

/// Puts the numbers of the cells `from` to `to` into `numbers`, skipping
/// text, yes-or-no and empty cells, as a spreadsheet does in a range.
fn gather(
    from: &Ref,
    to: &Ref,
    read: &dyn Fn(Cell) -> Input,
    used: Option<(u32, u32)>,
    budget: &mut u64,
    numbers: &mut Vec<f64>,
) -> Result<(), String> {
    let Some((last_row, last_column)) = used else {
        return Ok(());
    };
    let ((top, bottom), (left, right)) = span(from, to);
    let (bottom, right) = (bottom.min(last_row), right.min(last_column));
    if top > bottom || left > right {
        return Ok(());
    }
    let cells = u64::from(bottom - top + 1) * u64::from(right - left + 1);
    *budget = budget
        .checked_sub(cells)
        .ok_or("the formula reads too many cells; give smaller ranges.")?;
    for row in top..=bottom {
        for column in left..=right {
            match read(Cell { row, column }) {
                Input::Number(n) => numbers.push(n),
                Input::Unknown(why) => return Err(why),
                Input::Bool(_) | Input::Text | Input::Empty => {}
            }
        }
    }
    Ok(())
}

fn eval(
    expr: &Expr,
    read: &dyn Fn(Cell) -> Input,
    used: Option<(u32, u32)>,
    budget: &mut u64,
) -> Result<f64, String> {
    Ok(match expr {
        Expr::Number(n) => *n,
        Expr::Ref(r) => counted(read, r.cell)?,
        Expr::Neg(inner) => -eval(inner, read, used, budget)?,
        Expr::Group(inner) => eval(inner, read, used, budget)?,
        Expr::Binary(left, op, right) => {
            let (a, b) = (
                eval(left, read, used, budget)?,
                eval(right, read, used, budget)?,
            );
            match op {
                Operator::Add => a + b,
                Operator::Sub => a - b,
                Operator::Mul => a * b,
                Operator::Div if b == 0.0 => {
                    return Err("it divides by zero (#DIV/0! in a spreadsheet).".into());
                }
                Operator::Div => a / b,
            }
        }
        Expr::Call(Function::Round, args) => {
            let [Arg::Expr(x), Arg::Expr(digits)] = args.as_slice() else {
                return Err("ROUND takes a number and how many digits to keep.".into());
            };
            let x = eval(x, read, used, budget)?;
            let digits = eval(digits, read, used, budget)?.trunc().clamp(-15.0, 15.0);
            round(x, digits as i32)
        }
        Expr::Call(function, args) => {
            let mut numbers = Vec::new();
            for arg in args {
                match arg {
                    Arg::Range(from, to) => gather(from, to, read, used, budget, &mut numbers)?,
                    // A cell on its own counts as a range of one.
                    Arg::Expr(Expr::Ref(r)) => gather(r, r, read, used, budget, &mut numbers)?,
                    Arg::Expr(expr) => numbers.push(eval(expr, read, used, budget)?),
                }
            }
            let sum: f64 = numbers.iter().sum();
            match function {
                Function::Sum => sum,
                Function::Count => numbers.len() as f64,
                Function::Average if numbers.is_empty() => {
                    return Err(
                        "AVERAGE has no numbers to work on (#DIV/0! in a spreadsheet).".into(),
                    );
                }
                Function::Average => sum / numbers.len() as f64,
                Function::Min => numbers.iter().copied().reduce(f64::min).unwrap_or(0.0),
                Function::Max => numbers.iter().copied().reduce(f64::max).unwrap_or(0.0),
                Function::Round => unreachable!("ROUND is worked out above"),
            }
        }
    })
}

/// `x` rounded to `digits` places, halves away from zero, as a spreadsheet
/// rounds: 2.675 is taken at the fifteen digits a spreadsheet keeps, so it
/// rounds to 2.68 and not, as its nearest binary number would, to 2.67.
fn round(x: f64, digits: i32) -> f64 {
    // A power of ten above 1 is exact; its inverse is not.
    let scale = 10f64.powi(digits.abs());
    let scaled = match digits >= 0 {
        true => x * scale,
        false => x / scale,
    };
    let scaled = format!("{scaled:.14e}").parse::<f64>().unwrap_or(scaled);
    match digits >= 0 {
        true => scaled.round() / scale,
        false => scaled.round() * scale,
    }
}

/// A rectangle of cells a formula reads, on the sheet named or, without a
/// name, on the formula's own.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Area {
    pub sheet: Option<String>,
    pub first: Cell,
    pub last: Cell,
}

impl Area {
    /// Whether the area holds `cell`, on whatever sheet it is.
    pub(crate) fn holds(&self, cell: Cell) -> bool {
        (self.first.row..=self.last.row).contains(&cell.row)
            && (self.first.column..=self.last.column).contains(&cell.column)
    }
}

/// What a word in a formula names where it stands for cells.
enum Part {
    Cell(Cell),
    Column(u32),
    Row(u32),
}

/// The cells any formula a spreadsheet keeps may read, as far as Trice can
/// tell without working it out: every reference and range in it, on its
/// own sheet or another. `None` when nothing bounds what it reads: a
/// defined name, INDIRECT or OFFSET, a table, another file, several sheets
/// at once or a spilled range.
pub(crate) fn reach(text: &str) -> Option<Vec<Area>> {
    #[derive(PartialEq)]
    enum T {
        Word(String),
        Quoted(String),
        Bang,
        Colon,
        Open,
        Hash,
        Other,
    }
    let chars: Vec<char> = text.trim().trim_start_matches('=').chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\');
        match c {
            '"' | '\'' => {
                let mut quoted = String::new();
                i += 1;
                loop {
                    match chars.get(i) {
                        None => return None,
                        Some(&q) if q == c && chars.get(i + 1) == Some(&c) => {
                            quoted.push(c);
                            i += 2;
                        }
                        Some(&q) if q == c => break,
                        Some(&q) => {
                            quoted.push(q);
                            i += 1;
                        }
                    }
                }
                i += 1;
                if c == '\'' {
                    toks.push(T::Quoted(quoted));
                }
            }
            '[' | ']' => return None,
            '!' => (toks.push(T::Bang), i += 1).1,
            ':' => (toks.push(T::Colon), i += 1).1,
            '(' => (toks.push(T::Open), i += 1).1,
            // An error such as #REF! or #N/A is a value; # right after a
            // cell spills it.
            '#' => {
                let spills = i > 0 && (word(chars[i - 1]) || chars[i - 1] == ')');
                i += 1;
                match spills || !chars.get(i).is_some_and(|c| c.is_alphabetic()) {
                    true => toks.push(T::Hash),
                    false => {
                        while chars
                            .get(i)
                            .is_some_and(|&c| c.is_alphanumeric() || matches!(c, '/' | '_'))
                        {
                            i += 1;
                        }
                        if matches!(chars.get(i), Some('!' | '?')) {
                            i += 1;
                        }
                    }
                }
            }
            c if word(c) => {
                let start = i;
                while i < chars.len() && word(chars[i]) {
                    i += 1;
                }
                toks.push(T::Word(chars[start..i].iter().collect()));
            }
            _ => (toks.push(T::Other), i += 1).1,
        }
    }
    let part = |word: &str| -> Option<Part> {
        if let Some(r) = reference(word) {
            return Some(Part::Cell(r.cell));
        }
        let bare = word.strip_prefix('$').unwrap_or(word);
        if let Some(column) = column_number(bare) {
            return Some(Part::Column(column));
        }
        bare.parse::<u32>()
            .ok()
            .filter(|row| (1..=MOST_ROWS).contains(row))
            .map(Part::Row)
    };
    let mut areas = Vec::new();
    let mut at = 0;
    while at < toks.len() {
        let next = toks.get(at + 1);
        let sheet = match (&toks[at], next) {
            (T::Quoted(name), Some(T::Bang)) => Some(name.clone()),
            (T::Word(name), Some(T::Bang)) => Some(name.clone()),
            (T::Quoted(_) | T::Bang | T::Hash, _) => return None,
            (T::Word(name), Some(T::Open)) => {
                let name = name.to_ascii_uppercase();
                let name = name.rsplit('.').next().unwrap_or(&name);
                if matches!(name, "INDIRECT" | "OFFSET") {
                    return None;
                }
                at += 1;
                continue;
            }
            (T::Word(_), _) => None,
            _ => {
                at += 1;
                continue;
            }
        };
        if sheet.is_some() {
            at += 2;
        }
        let Some(T::Word(word)) = toks.get(at) else {
            return None;
        };
        let to = match (toks.get(at + 1), toks.get(at + 2)) {
            (Some(T::Colon), Some(T::Word(to))) => Some(to),
            _ => None,
        };
        at += if to.is_some() { 3 } else { 1 };
        if matches!(toks.get(at), Some(T::Bang | T::Hash)) {
            return None;
        }
        let (first, last) = match (part(word), to.map(|to| part(to))) {
            (Some(Part::Cell(a)), None) => (a, a),
            (Some(Part::Cell(a)), Some(Some(Part::Cell(b)))) => (a, b),
            (Some(Part::Column(a)), Some(Some(Part::Column(b)))) => (
                Cell { row: 1, column: a },
                Cell {
                    row: MOST_ROWS,
                    column: b,
                },
            ),
            (Some(Part::Row(a)), Some(Some(Part::Row(b)))) => (
                Cell { row: a, column: 0 },
                Cell {
                    row: b,
                    column: MOST_COLUMNS - 1,
                },
            ),
            // A number, or TRUE or FALSE, on its own.
            (_, None) if sheet.is_none() && !word.starts_with(|c: char| c.is_alphabetic()) => {
                continue;
            }
            (_, None)
                if sheet.is_none()
                    && ["TRUE", "FALSE"].contains(&word.to_ascii_uppercase().as_str()) =>
            {
                continue;
            }
            _ => return None,
        };
        areas.push(Area {
            sheet,
            first: Cell {
                row: first.row.min(last.row),
                column: first.column.min(last.column),
            },
            last: Cell {
                row: first.row.max(last.row),
                column: first.column.max(last.column),
            },
        });
    }
    Some(areas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(name: &str) -> Cell {
        Cell::parse(name).unwrap()
    }

    /// A sheet of numbers in column D, rows 2 to 4, and a name in A1.
    fn sheet(at: Cell) -> Input {
        match (at.row, at.column) {
            (1, 0) => Input::Text,
            (2, 3) => Input::Number(10.0),
            (3, 3) => Input::Number(2.5),
            (4, 3) => Input::Number(-0.5),
            (5, 3) => Input::Text,
            (6, 3) => Input::Bool(true),
            _ => Input::Empty,
        }
    }

    fn value(text: &str) -> Result<f64, String> {
        Formula::parse(text)?.value(&sheet, Some((6, 3)))
    }

    #[test]
    fn a_formula_reads_back_as_written_and_works_out_like_a_spreadsheet() {
        let sum = Formula::parse("= sum(d2:d6)").unwrap();
        assert_eq!(sum.text(), "SUM(D2:D6)");
        // Text and yes-or-no in a range are skipped.
        assert_eq!(sum.value(&sheet, Some((6, 3))), Ok(12.0));
        assert_eq!(value("COUNT(D1:D100)"), Ok(3.0));
        assert_eq!(value("AVERAGE(D2:D4)"), Ok(4.0));
        assert_eq!(value("MIN(D2:D4)"), Ok(-0.5));
        assert_eq!(value("MAX(D2,D3,7)"), Ok(10.0));
        assert_eq!(value("MAX(E1:E9)"), Ok(0.0));
        assert_eq!(value("-(D2+D3)*2/5"), Ok(-5.0));
        assert_eq!(value("D2-D3-D4"), Ok(8.0));
        assert_eq!(value("D6+D9+1"), Ok(2.0));
        assert_eq!(value("ROUND(2.675,2)"), Ok(2.68));
        assert_eq!(value("ROUND(-2.5,0)"), Ok(-3.0));
        assert_eq!(value("ROUND(1234,-2)"), Ok(1200.0));
        assert_eq!(value("1.5e3+.5"), Ok(1500.5));
        let kept = Formula::parse("ROUND(D2/($D$2+1),2)").unwrap();
        assert_eq!(kept.text(), "ROUND(D2/($D$2+1),2)");
        assert_eq!(Formula::parse(&kept.text()).unwrap(), kept);
    }

    #[test]
    fn a_formula_fills_like_a_spreadsheet_and_knows_what_it_reads() {
        let share = Formula::parse("C2*D2/$D$12+SUM(B$2:B2)").unwrap();
        assert_eq!(share.moved(3, 0).unwrap().text(), "C5*D5/$D$12+SUM(B$2:B5)");
        assert_eq!(share.moved(0, 2).unwrap().text(), "E2*F2/$D$12+SUM(D$2:D2)");
        assert!(Formula::parse("D2").unwrap().moved(MOST_ROWS, 0).is_err());
        let total = Formula::parse("SUM(D2:D11)").unwrap();
        assert!(total.reads(cell("D7")) && !total.reads(cell("D12")) && !total.reads(cell("E7")));
        assert!(Formula::parse("D12*2").unwrap().reads(cell("D12")));
    }

    #[test]
    fn nothing_outside_the_grammar_is_ever_a_formula() {
        for (text, says) in [
            ("HYPERLINK(\"http://x\")", "holds no text"),
            ("cmd|' /c calc'!A0", "cannot be in a formula"),
            ("Sheet2!A1", "never another sheet"),
            ("[1]Sheet1!A1", "never another sheet"),
            ("WEBSERVICE(A1)", "WEBSERVICE is not a function"),
            ("INDIRECT(A1)", "INDIRECT is not a function"),
            ("SUM(D:D)", "not a whole column"),
            ("D2:D11", "goes inside SUM"),
            ("SUM()", "needs something"),
            ("ROUND(D2:D3,1)", "ROUND takes"),
            ("(1+2", "not closed"),
            ("1+", "ends too early"),
            ("Total", "not a cell"),
            ("A0", "not a cell"),
            ("", "empty"),
        ] {
            let refused = Formula::parse(text).unwrap_err();
            assert!(refused.contains(says), "{text}: {refused}");
        }
        let deep = format!("{}1{}", "(".repeat(40), ")".repeat(40));
        assert!(Formula::parse(&deep).unwrap_err().contains("nests"));
    }

    #[test]
    fn a_formula_that_cannot_be_worked_out_says_why() {
        assert!(value("D2/0").unwrap_err().contains("#DIV/0!"));
        assert!(value("AVERAGE(E1:E3)").unwrap_err().contains("no numbers"));
        assert!(value("A1+1").unwrap_err().contains("A1 holds text"));
        let unknown = |_: Cell| Input::Unknown("D3 holds the error #N/A".into());
        let sum = Formula::parse("SUM(D2:D4)").unwrap();
        assert_eq!(
            sum.value(&unknown, Some((4, 3))),
            Err("D3 holds the error #N/A".into())
        );
        let huge = Formula::parse("SUM(A1:XFD1048576)").unwrap();
        let full = |_: Cell| Input::Number(1.0);
        let refused = huge.value(&full, Some((MOST_ROWS, MOST_COLUMNS - 1)));
        assert!(refused.unwrap_err().contains("too many cells"));
        assert_eq!(huge.value(&full, Some((3, 1))), Ok(6.0));
    }

    #[test]
    fn what_any_formula_reads_is_bounded_or_said_to_be_unbounded() {
        let area = |sheet: Option<&str>, first: &str, last: &str| Area {
            sheet: sheet.map(str::to_owned),
            first: cell(first),
            last: cell(last),
        };
        let whole = |first: &str, last: &str| Area {
            sheet: None,
            first: cell(first),
            last: Cell {
                row: MOST_ROWS,
                column: cell(last).column,
            },
        };
        let cases = [
            ("=SUM(D2:D11)", vec![area(None, "D2", "D11")]),
            (
                "VLOOKUP($A2,Prices!$A:$B,2,FALSE)",
                vec![
                    area(None, "A2", "A2"),
                    Area {
                        sheet: Some("Prices".into()),
                        ..whole("A1", "B1")
                    },
                ],
            ),
            (
                "'Bob''s list'!B3*2+B4",
                vec![area(Some("Bob's list"), "B3", "B3"), area(None, "B4", "B4")],
            ),
            (
                "IF(A1>0,\"Total!B9 (x)\",#N/A)+IFERROR(C9,#DIV/0!)",
                vec![area(None, "A1", "A1"), area(None, "C9", "C9")],
            ),
            ("SUM(B2:A1)*1.5E+3", vec![area(None, "A1", "B2")]),
            (
                "_xlfn.XLOOKUP(E1,A:A,C:C)",
                vec![area(None, "E1", "E1"), whole("A1", "A1"), whole("C1", "C1")],
            ),
            ("TRUE", vec![]),
        ];
        for (text, areas) in cases {
            assert_eq!(reach(text), Some(areas), "{text}");
        }
        let rows = reach("SUM(2:3)").unwrap();
        assert_eq!((rows[0].first, rows[0].last.row), (cell("A2"), 3));
        assert!(rows[0].holds(cell("XFD3")) && !rows[0].holds(cell("A4")));
        for text in [
            "Total*2",
            "INDIRECT(\"A\"&B1)",
            "OFFSET(A1,1,1)",
            "SUM(Table1[Amount])",
            "[1]Sheet1!A1",
            "SUM(Jan:Dec!B2)",
            "SUM(A1#)",
            "LET(x,A1,x*2)",
            "\"open",
        ] {
            assert_eq!(reach(text), None, "{text}");
        }
    }
}
