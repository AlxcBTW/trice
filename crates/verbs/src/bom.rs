//! A guard for commands that would put a byte order mark into a file a
//! parser reads: Windows PowerShell 5.1 writes one with `-Encoding UTF8`,
//! and `Out-File`, `Tee-Object` and `>` write UTF-16 with one. A JSON, YAML
//! or TOML parser then fails on the first byte, and the file looks fine in
//! an editor. The command is refused before the user is asked, so they are
//! never asked to approve what Trice already knows breaks the file.
//!
//! Every write is judged by its own target. A command that reads a JSON
//! file and writes text somewhere else runs; so does a redirect to
//! `$null`, which is never a file. A target held in a variable counts as
//! structured only when the command assigns a structured name to it.

/// File types whose parsers reject a byte order mark.
const STRUCTURED: [&str; 6] = [".json", ".jsonc", ".json5", ".yaml", ".yml", ".toml"];

/// What a command that writes text to a file does about the mark.
#[derive(Clone, Copy, PartialEq)]
enum Writer {
    /// Writes a mark only when told an encoding that has one.
    Content,
    /// Writes UTF-16 with a mark unless told another encoding.
    OutFile,
    /// Has no encoding parameter in Windows PowerShell 5.1: always UTF-16
    /// with a mark.
    Tee,
}

/// The writing commands and their aliases, in lower case.
fn writer(name: &str) -> Option<Writer> {
    match name {
        "set-content" | "add-content" | "sc" | "ac" => Some(Writer::Content),
        "out-file" => Some(Writer::OutFile),
        "tee-object" | "tee" => Some(Writer::Tee),
        _ => None,
    }
}

/// What to do instead, for the model.
const INSTEAD: &str = "Not run: this would write a byte order mark into a JSON, YAML or TOML \
file, and the program that reads it would fail on it. In Windows PowerShell, -Encoding UTF8, \
Out-File and > all add one. Write the file without it, such as \
[System.IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false))), \
and change one setting by reading the file, changing the value and writing all of it back that way.";

/// Why `command`, for Windows PowerShell, must not run, if it would write
/// a byte order mark into a structured file.
pub(crate) fn hazard(command: &str) -> Option<&'static str> {
    let statements = statements(&normalize(&command.to_lowercase()));
    let context = Context::new(statements);
    context
        .statements
        .iter()
        .any(|statement| context.writes_a_mark(statement))
        .then_some(INSTEAD)
}

/// What the whole command says about its variables.
struct Context {
    statements: Vec<String>,
    /// Variables that are set to an encoding with a mark.
    marking: Vec<String>,
}

impl Context {
    fn new(statements: Vec<String>) -> Self {
        let marking = statements
            .iter()
            .filter(|statement| has_mark_encoding(statement))
            .filter_map(|statement| assigned(statement))
            .collect();
        Self {
            statements,
            marking,
        }
    }

    /// Whether one statement writes a byte order mark into a structured file.
    fn writes_a_mark(&self, statement: &str) -> bool {
        self.redirects(statement) || self.dotnet_write(statement) || self.cmdlet_write(statement, 0)
    }

    /// Whether a `>` or `>>` of `statement` writes into a structured file.
    fn redirects(&self, statement: &str) -> bool {
        let chars: Vec<char> = statement.chars().collect();
        let layout = layout(&chars);
        (0..chars.len()).any(|at| {
            if chars[at] != '>' || !layout[at].0 || at == 0 {
                return false;
            }
            // `->`, `=>` and the second `>` of `>>` are not redirects.
            if ['-', '=', '>'].contains(&chars[at - 1]) {
                return false;
            }
            let mut from = at + 1;
            while chars.get(from) == Some(&'>') {
                from += 1;
            }
            // `2>&1` joins streams.
            if chars.get(from) == Some(&'&') {
                return false;
            }
            while chars.get(from).is_some_and(|c| c.is_whitespace()) {
                from += 1;
            }
            let target = read_target(&chars[from.min(chars.len())..]);
            !target.is_empty() && self.structured_target(&target)
        })
    }

    /// Whether `statement` calls a .NET writer with an encoding that has a
    /// mark, on a structured file.
    fn dotnet_write(&self, statement: &str) -> bool {
        let marks =
            has_mark_encoding(statement) || self.marking.iter().any(|n| mentions(statement, n));
        marks
            && [
                "writealltext",
                "writealllines",
                "appendalltext",
                "appendalllines",
                "streamwriter",
            ]
            .iter()
            .any(|call| {
                statement.match_indices(call).any(|(at, _)| {
                    let target = first_argument(&statement[at + call.len()..]);
                    !target.is_empty() && self.structured_target(&target)
                })
            })
    }

    /// Whether `statement` holds a writing command that writes a mark into
    /// a structured file. `depth` stops runaway nesting.
    fn cmdlet_write(&self, statement: &str, depth: usize) -> bool {
        split_top(statement, |c| c == '|')
            .iter()
            .any(|segment| self.segment_write(segment, depth))
    }

    fn segment_write(&self, segment: &str, depth: usize) -> bool {
        let tokens = split_top(segment, char::is_whitespace);
        tokens.iter().enumerate().any(|(at, token)| {
            if let Some(inner) = group_inside(token) {
                return depth < 8
                    && statements(&normalize(inner))
                        .iter()
                        .any(|statement| self.cmdlet_write(statement, depth + 1));
            }
            let name = token.trim_start_matches(['{', '&', '.']);
            let Some(kind) = writer(name) else {
                return false;
            };
            let at_command = at == 0
                || name.len() < token.len()
                || tokens.get(at - 1).is_some_and(|before| {
                    ["{", "}", "&", ".", "else", "try", "finally", "do"].contains(&before.as_str())
                        || before.ends_with('{')
                });
            at_command && self.marks(kind, &tokens[at + 1..])
        })
    }

    /// Whether the writer, given `arguments`, puts a mark into a
    /// structured file.
    fn marks(&self, kind: Writer, arguments: &[String]) -> bool {
        let encodings = encodings(&arguments.join(" "));
        let marks = match kind {
            Writer::Tee => true,
            Writer::OutFile => encodings.is_empty() || encodings.iter().any(|n| marking_name(n)),
            Writer::Content => encodings.iter().any(|n| marking_name(n)),
        };
        marks && target_of(arguments).is_some_and(|target| self.structured_target(&target))
    }

    /// Whether a write to `target` (as written, with its quotes) lands in
    /// a structured file.
    fn structured_target(&self, target: &str) -> bool {
        let bare = target.trim_matches(['"', '\'']);
        if bare == "$null" || bare == "${null}" {
            return false;
        }
        if names_structured(target) {
            return true;
        }
        !target.starts_with('\'')
            && variables_in(target)
                .iter()
                .any(|name| self.assigns_structured(name))
    }

    /// Whether the command sets the variable to something that names a
    /// structured file.
    fn assigns_structured(&self, name: &str) -> bool {
        self.statements.iter().any(|statement| {
            [format!("${name}"), format!("${{{name}}}")]
                .iter()
                .any(|variable| {
                    statement.match_indices(variable.as_str()).any(|(at, _)| {
                        let rest = &statement[at + variable.len()..];
                        if !variable.ends_with('}') && rest.starts_with(is_name) {
                            return false;
                        }
                        let rest = rest.trim_start();
                        let value = if let Some(value) = rest.strip_prefix("+=") {
                            value
                        } else if let Some(value) = rest.strip_prefix('=') {
                            if value.starts_with(['=', '~']) {
                                return false;
                            }
                            value
                        } else if let Some(value) = rest.strip_prefix("in ") {
                            value
                        } else {
                            return false;
                        };
                        split_top(value, char::is_whitespace)
                            .iter()
                            .any(|token| names_structured(token))
                    })
                })
        })
    }
}

/// Whether `c` can be part of a variable's name.
fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == ':'
}

/// The variables a piece of text mentions, such as `$p` and `${p}`.
fn variables_in(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    for at in 0..chars.len() {
        if chars[at] != '$' {
            continue;
        }
        let mut from = at + 1;
        if chars.get(from) == Some(&'{') {
            from += 1;
        }
        let name: String = chars[from.min(chars.len())..]
            .iter()
            .copied()
            .take_while(|&c| is_name(c))
            .collect();
        if !name.is_empty() && name != "null" && name != "_" {
            found.push(name);
        }
    }
    found
}

/// Whether `statement` mentions the variable `name`.
fn mentions(statement: &str, name: &str) -> bool {
    let variable = format!("${name}");
    statement.match_indices(&variable).any(|(at, _)| {
        !statement[at + variable.len()..]
            .chars()
            .next()
            .is_some_and(is_name)
    })
}

/// The variable a statement of the form `$name = ...` sets.
fn assigned(statement: &str) -> Option<String> {
    let rest = statement.trim_start().strip_prefix('$')?;
    let name: String = rest.chars().take_while(|&c| is_name(c)).collect();
    let after = rest[name.len()..].trim_start();
    (!name.is_empty() && after.starts_with('=') && !after.starts_with("==")).then_some(name)
}

/// Whether `text`, a file name or a path as written, names a structured
/// file. An unquoted `$resp.json` is a property of a variable, not a file.
fn names_structured(text: &str) -> bool {
    let quoted = text.starts_with(['"', '\'']);
    let name = text.trim_matches(['"', '\'']);
    let property = !quoted
        && name.starts_with('$')
        && name[1..]
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    !property && STRUCTURED.iter().any(|ext| ends_a_name(name, ext))
}

/// Whether `text` holds `ext` at the end of a file name.
fn ends_a_name(text: &str, ext: &str) -> bool {
    text.match_indices(ext).any(|(at, _)| {
        text[at + ext.len()..]
            .chars()
            .next()
            .is_none_or(|next| !(next.is_alphanumeric() || next == '_'))
    })
}

/// Whether an encoding name given to a parameter has a mark in Windows
/// PowerShell 5.1.
fn marking_name(name: &str) -> bool {
    ["utf8", "unicode", "utf32", "bigendianunicode"].contains(&name)
}

/// The values given to an encoding parameter (`-Encoding`, `-Enc`) in `text`.
fn encodings(text: &str) -> Vec<String> {
    text.match_indices("-enc")
        .map(|(at, _)| {
            let rest = &text[at + "-enc".len()..];
            let rest = rest.trim_start_matches(|c: char| c.is_alphabetic());
            rest.trim_start_matches(|c: char| c == ':' || c == '=' || c.is_whitespace())
                .trim_start_matches(['"', '\''])
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect()
        })
        .collect()
}

/// Switches of the writing commands, which take no value.
const SWITCHES: [&str; 12] = [
    "force",
    "append",
    "nonewline",
    "noclobber",
    "whatif",
    "confirm",
    "passthru",
    "usetransaction",
    "asbytestream",
    "wait",
    "verbose",
    "debug",
];

/// Where a writing command writes: the value of `-Path`, `-FilePath` or
/// `-LiteralPath`, else the first argument that is not a parameter or the
/// value of one. Quotes stay on, so a path with spaces is whole.
fn target_of(arguments: &[String]) -> Option<String> {
    let mut first = None;
    let mut at = 0;
    while at < arguments.len() {
        let argument = arguments[at].as_str();
        let parameter = argument
            .strip_prefix('-')
            .filter(|name| name.starts_with(|c: char| c.is_alphabetic()));
        if let Some(parameter) = parameter {
            let (name, value) = match parameter.split_once(':') {
                Some((name, value)) => (name, Some(value)),
                None => (parameter, None),
            };
            let path = ["path", "filepath", "literalpath", "lp", "pspath"].contains(&name)
                || (name.len() >= 2
                    && ["path", "filepath", "literalpath"]
                        .iter()
                        .any(|full| full.starts_with(name)));
            if path {
                let value = value.filter(|v| !v.is_empty()).or_else(|| {
                    arguments
                        .get(at + 1)
                        .map(String::as_str)
                        .filter(|next| !next.starts_with('-'))
                });
                return value.map(str::to_owned);
            }
            let switch = name.len() >= 2 && SWITCHES.iter().any(|full| full.starts_with(name));
            if value.is_none() && !switch {
                at += 1;
            }
        } else if first.is_none() && !argument.contains('>') && argument != "}" {
            first = Some(argument.to_owned());
        }
        at += 1;
    }
    first
}

/// The first argument of a .NET call, from the text after its name:
/// `('a.json', $t)` and `]::new('a.json')` give `'a.json'`.
fn first_argument(after: &str) -> String {
    let rest = after.trim_start();
    let rest = rest.strip_prefix(']').unwrap_or(rest).trim_start();
    let rest = rest.strip_prefix("::new").unwrap_or(rest).trim_start();
    let rest = rest.strip_prefix('(').unwrap_or(rest).trim_start();
    let chars: Vec<char> = rest.chars().collect();
    let layout = layout(&chars);
    let top = |at: usize| layout[at] == (true, 0);
    let end = (0..chars.len())
        .find(|&at| top(at) && (chars[at] == ',' || chars[at] == ')'))
        .or_else(|| (0..chars.len()).find(|&at| top(at) && chars[at].is_whitespace()))
        .unwrap_or(chars.len());
    chars[..end].iter().collect::<String>().trim().to_owned()
}

/// Whether `statement` builds an encoding that writes a mark:
/// `[Text.Encoding]::UTF8`, `Unicode`, `UTF32`, `BigEndianUnicode`, or a
/// `UTF8Encoding` made with `$true`. `UTF8Encoding($false)` is the way to
/// write without one.
fn has_mark_encoding(statement: &str) -> bool {
    let named = ["utf8", "unicode", "utf32", "bigendianunicode"]
        .iter()
        .any(|name| {
            let member = format!("encoding]::{name}");
            statement.match_indices(&member).any(|(at, _)| {
                !statement[at + member.len()..]
                    .chars()
                    .next()
                    .is_some_and(is_name)
            })
        });
    named
        || constructor_arguments(statement, "utf8encoding")
            .iter()
            .any(|arguments| arguments.first().is_some_and(|first| first == "$true"))
        || ["unicodeencoding", "utf32encoding"].iter().any(|class| {
            constructor_arguments(statement, class)
                .iter()
                .any(|arguments| arguments.get(1).is_none_or(|second| second != "$false"))
        })
}

/// The arguments of every construction of `class` in `statement`, as the
/// words between the commas.
fn constructor_arguments(statement: &str, class: &str) -> Vec<Vec<String>> {
    statement
        .match_indices(class)
        .map(|(at, _)| {
            let rest = statement[at + class.len()..].trim_start();
            let rest = rest.strip_prefix(']').unwrap_or(rest).trim_start();
            let rest = rest.strip_prefix("::new").unwrap_or(rest).trim_start();
            let rest = ["-argumentlist", "-args"]
                .iter()
                .find_map(|flag| rest.strip_prefix(flag))
                .unwrap_or(rest)
                .trim_start();
            let rest = rest.trim_start_matches(['@', '(']).trim_start();
            let rest = rest.split([')', '|', '}']).next().unwrap_or("");
            rest.split(',')
                .map(|word| word.split_whitespace().next().unwrap_or("").to_owned())
                .collect()
        })
        .collect()
}

/// What stands after a `>`: a quoted name whole, with its quotes, else up
/// to the next space, pipe, semicolon or closing parenthesis.
fn read_target(chars: &[char]) -> String {
    let Some(&first) = chars.first() else {
        return String::new();
    };
    if first == '"' || first == '\'' {
        let end = chars[1..].iter().position(|&c| c == first);
        return chars[..end.map_or(chars.len(), |e| e + 2)].iter().collect();
    }
    let target: String = chars
        .iter()
        .take_while(|c| !c.is_whitespace() && !"|;)".contains(**c))
        .collect();
    match target.contains('{') {
        true => target,
        false => target.trim_end_matches('}').to_owned(),
    }
}

/// The text inside a group `(...)`, `$(...)` or `@(...)`, if `token` is one.
fn group_inside(token: &str) -> Option<&str> {
    let open = token.find('(')?;
    token[..open]
        .chars()
        .all(|c| c == '$' || c == '@' || c == '{')
        .then(|| {
            let inner = &token[open + 1..];
            inner.strip_suffix(')').unwrap_or(inner)
        })
}

/// For each character: whether it stands outside quotes, and how deep in
/// parentheses. A backtick makes the next character plain.
fn layout(chars: &[char]) -> Vec<(bool, usize)> {
    let mut found = Vec::with_capacity(chars.len());
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    let mut escaped = false;
    for &c in chars {
        if escaped {
            found.push((false, depth));
            escaped = false;
        } else if let Some(open) = quote {
            found.push((false, depth));
            if c == '`' && open == '"' {
                escaped = true;
            } else if c == open {
                quote = None;
            }
        } else {
            found.push((true, depth));
            match c {
                '`' => escaped = true,
                '\'' | '"' => quote = Some(c),
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    found
}

/// Cuts `text` at every separator that stands outside quotes and
/// parentheses, and drops what is empty.
fn split_top(text: &str, is_separator: impl Fn(char) -> bool) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let layout = layout(&chars);
    let mut pieces = vec![String::new()];
    for (at, &c) in chars.iter().enumerate() {
        match is_separator(c) && layout[at] == (true, 0) {
            true => pieces.push(String::new()),
            false => pieces.last_mut().expect("one piece").push(c),
        }
    }
    pieces
        .into_iter()
        .map(|piece| piece.trim().to_owned())
        .filter(|piece| !piece.is_empty())
        .collect()
}

/// The statements of `text`: cut at line ends and semicolons.
fn statements(text: &str) -> Vec<String> {
    split_top(text, |c| c == ';' || c == '\n')
}

/// `text` with comments gone and each continued line joined to the next:
/// after a backtick, before a line that starts with `|` and after a line
/// that ends with one. Quoted text is left as it is.
fn normalize(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let layout = layout(&chars);
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let outside = layout[at].0;
        let starts_word = out
            .chars()
            .next_back()
            .is_none_or(|last| last.is_whitespace() || ";({|".contains(last));
        if outside && c == '#' && starts_word {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
            continue;
        }
        if outside && c == '<' && chars.get(at + 1) == Some(&'#') {
            at = chars[at..]
                .windows(2)
                .position(|pair| pair == ['#', '>'])
                .map_or(chars.len(), |end| at + end + 2);
            continue;
        }
        if outside && c == '`' {
            // A backtick before a line end joins the lines.
            let mut next = at + 1;
            if chars.get(next) == Some(&'\r') {
                next += 1;
            }
            if chars.get(next) == Some(&'\n') {
                out.push(' ');
                at = next + 1;
                continue;
            }
        }
        match c {
            '\r' if outside => {}
            '\n' if outside => {
                let after = chars[at + 1..].iter().find(|c| !c.is_whitespace());
                let before = out.trim_end_matches([' ', '\t']).chars().next_back();
                out.push(if after == Some(&'|') || before == Some('|') {
                    ' '
                } else {
                    '\n'
                });
            }
            _ => out.push(c),
        }
        at += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::hazard;

    #[test]
    fn utf8_encoding_into_a_json_file_is_refused() {
        for command in [
            "$j | ConvertTo-Json | Set-Content $env:APPDATA\\Code\\User\\settings.json -Encoding UTF8",
            "Set-Content -Path 'a.json' -Value $t -Encoding:utf8",
            "$p = \"$env:APPDATA\\Code\\User\\settings.json\"\n$t | Set-Content $p -Encoding UTF8",
            "$t | Out-File settings.json",
            "$t | Out-File -FilePath cfg.yaml -Encoding Unicode",
            "Add-Content app.toml 'x = 1' -Enc UTF8",
            "'{}' > settings.json",
            "$p = 'a.json'; $t >> $p",
            "[IO.File]::WriteAllText('a.json', $t, [Text.Encoding]::UTF8)",
        ] {
            assert!(hazard(command).is_some(), "{command}");
        }
    }

    #[test]
    fn dotnet_writes_with_a_mark_are_refused() {
        for encoding in [
            "(New-Object System.Text.UTF8Encoding($true))",
            "(New-Object System.Text.UTF8Encoding $true)",
            "[Text.UTF8Encoding]::new($true)",
            "[Text.Encoding]::UTF8",
            "[Text.Encoding]::Unicode",
            "[Text.Encoding]::UTF32",
            "[Text.Encoding]::BigEndianUnicode",
        ] {
            for write in [
                format!("[IO.File]::WriteAllText('a.json', $t, {encoding})"),
                format!("[IO.File]::WriteAllLines('a.yaml', $lines, {encoding})"),
                format!("[IO.File]::AppendAllText('a.toml', $t, {encoding})"),
                format!("$w = New-Object System.IO.StreamWriter('a.json', $false, {encoding})"),
                format!("$w = [IO.StreamWriter]::new('a.json', $false, {encoding})"),
            ] {
                assert!(hazard(&write).is_some(), "{write}");
            }
        }
        // The encoding may be made on another line.
        assert!(
            hazard(
                "$e = [Text.UTF8Encoding]::new($true)\n[IO.File]::WriteAllText('a.json', $t, $e)"
            )
            .is_some()
        );
    }

    #[test]
    fn dotnet_writes_without_a_mark_run() {
        for command in [
            "[System.IO.File]::WriteAllText('a.json', $t, (New-Object System.Text.UTF8Encoding($false)))",
            "[IO.File]::WriteAllText('a.json', $t, [Text.UTF8Encoding]::new($false))",
            "$w = [IO.StreamWriter]::new('a.json', $false, [Text.UTF8Encoding]::new($false))",
            "[IO.File]::WriteAllText('a.json', $t, [Text.Encoding]::ASCII)",
            // A mark, but not in a structured file.
            "$j = Get-Content a.json; [IO.File]::WriteAllText('notes.txt', $t, [Text.Encoding]::UTF8)",
        ] {
            assert_eq!(hazard(command), None, "{command}");
        }
    }

    #[test]
    fn null_is_never_a_file() {
        for command in [
            "Get-Content package.json 2>$null | ConvertFrom-Json",
            "Get-Content package.json > $null",
            "Get-Content package.json *>$null",
            "Get-Content package.json 2>$null; Get-Content a.yaml 2>$null",
            "Get-Content package.json | Out-Null",
            "Get-Content package.json | ConvertFrom-Json | Out-Null",
            "$p = 'a.json'; Get-Content $p 2>$null",
        ] {
            assert_eq!(hazard(command), None, "{command}");
        }
    }

    #[test]
    fn tee_and_the_short_aliases_are_writers() {
        for command in [
            "$t | Tee-Object -FilePath a.json",
            "$t | tee a.json | Out-Null",
            "$t | tee -Append cfg.yaml",
            "sc a.json $t -Encoding UTF8",
            "ac app.toml x -enc utf8",
            "if ($n) { sc a.json $t -Encoding UTF8 }",
            "Get-ChildItem | ForEach-Object { $_ | tee x.json }",
            "(sc a.json $t -Encoding UTF8)",
        ] {
            assert!(hazard(command).is_some(), "{command}");
        }
        for command in [
            "$t | tee -Variable v",
            "$t | tee notes.txt",
            "sc a.json $t",
            "ac a.json $t -Encoding ASCII",
            "sc.exe query a.json",
        ] {
            assert_eq!(hazard(command), None, "{command}");
        }
    }

    #[test]
    fn lines_continue_and_quotes_hide_separators() {
        for command in [
            "Set-Content a.json `\n  -Value $t -Encoding UTF8",
            "$t |\n  Out-File a.json",
            "$t\n  | Out-File a.json",
            "Write-Host 'a;b'; $t > a.json",
            "Write-Host \"say `\"hi`\"\"; $t > a.json",
            "# note\n$t > a.json",
        ] {
            assert!(hazard(command).is_some(), "{command}");
        }
        for command in [
            "Write-Host 'a; $t | Out-File a.json'",
            "Write-Host \"see > a.json\"",
            "# $t > a.json",
            "<# $t > a.json #>\nGet-Date",
        ] {
            assert_eq!(hazard(command), None, "{command}");
        }
    }

    #[test]
    fn each_write_is_judged_by_its_own_target() {
        for command in [
            "Get-ChildItem *.json | Out-File list.txt",
            "Get-Content package.json | Set-Content report.csv -Encoding UTF8",
            "$resp.json | Out-File out.txt",
            "$x = $resp.json; $x | Out-File out.txt",
            "$t | Out-File $p",
            "$p = 'notes.txt'; $t > $p; Get-Content a.json",
            "$t | Out-File -FilePath out.txt; Get-Content a.json",
            "Set-Content -Value $t out.txt -Encoding UTF8; Get-Content a.json",
        ] {
            assert_eq!(hazard(command), None, "{command}");
        }
        for command in [
            "$p = Join-Path $dir 'a.json'; $t | Out-File $p",
            "foreach ($f in 'a.json') { $t > $f }",
            "$t | Out-File \"$dir\\a.json\"",
        ] {
            assert!(hazard(command).is_some(), "{command}");
        }
    }

    #[test]
    fn a_quoted_target_with_spaces_is_read_whole() {
        for command in [
            "$t > \"C:\\Users\\Some Name\\app\\settings.json\"",
            "$t >> 'C:\\Users\\Some Name\\app.yaml'",
            "Set-Content -Path \"C:\\Users\\Some Name\\app\\settings.json\" -Value $t -Encoding UTF8",
            "$t | Out-File -FilePath 'C:\\a b\\x.toml'",
            "Set-Content -LiteralPath 'C:\\a b\\x.json' $t -Encoding UTF8",
        ] {
            assert!(hazard(command).is_some(), "{command}");
        }
        for command in [
            "$t > \"C:\\Users\\Some Name\\notes.txt\"",
            "Set-Content -Path \"C:\\Some Name\\x.txt\" $t -Encoding UTF8",
        ] {
            assert_eq!(hazard(command), None, "{command}");
        }
    }

    #[test]
    fn other_writes_and_reads_run() {
        for command in [
            "$t | Set-Content notes.txt -Encoding UTF8",
            "Get-Content a.json -Encoding UTF8 | ConvertFrom-Json",
            "Get-Content a.json -Encoding UTF8 | Set-Content b.json",
            "Get-Content a.json | Set-Content a.json",
            "Set-Content a.json -Encoding utf8NoBOM",
            "Get-ChildItem *.json 2>&1 | Out-String",
            "Get-ChildItem *.jsonl | Out-File list.txt -Encoding ascii",
            "if ($n -gt 1) { 'a' -> $x }; Set-Content x.json $t -Encoding ASCII",
        ] {
            assert_eq!(hazard(command), None, "{command}");
        }
    }

    #[test]
    fn the_refusal_names_the_safe_way() {
        let why = hazard("'{}' > a.json").expect("refused");
        assert!(
            why.contains(
                "WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false)))"
            )
        );
    }
}
