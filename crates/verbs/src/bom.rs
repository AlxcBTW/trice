//! A guard for commands that would put a byte order mark into a file a
//! parser reads: Windows PowerShell 5.1 writes one with `-Encoding UTF8`,
//! and `Out-File` and `>` write UTF-16 with one. A JSON, YAML or TOML
//! parser then fails on the first byte, and the file looks fine in an
//! editor. The command is refused before the user is asked, so they are
//! never asked to approve what Trice already knows breaks the file.

/// File types whose parsers reject a byte order mark.
const STRUCTURED: [&str; 6] = [".json", ".jsonc", ".json5", ".yaml", ".yml", ".toml"];

/// Commands that write text to a file.
const WRITERS: [&str; 3] = ["set-content", "add-content", "out-file"];

/// What to do instead, for the model.
const INSTEAD: &str = "Not run: this would write a byte order mark into a JSON, YAML or TOML \
file, and the program that reads it would fail on it. In Windows PowerShell, -Encoding UTF8, \
Out-File and > all add one. Write the file without it, such as \
[System.IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false))), \
and change one setting by reading the file, changing the value and writing all of it back that way.";

/// Why `command`, for Windows PowerShell, must not run, if it would write
/// a byte order mark into a structured file.
pub(crate) fn hazard(command: &str) -> Option<&'static str> {
    let lower = command.to_lowercase();
    // The path may sit in a variable set on another line, so the command
    // as a whole has to name such a file; the write itself is judged alone.
    if !names_structured(&lower) {
        return None;
    }
    lower
        .split(['\n', ';'])
        .any(writes_a_mark)
        .then_some(INSTEAD)
}

/// Whether `text` holds the name of a structured file.
fn names_structured(text: &str) -> bool {
    STRUCTURED.iter().any(|ext| ends_a_name(text, ext))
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

/// Whether one statement writes a byte order mark.
fn writes_a_mark(statement: &str) -> bool {
    let writer = WRITERS
        .iter()
        .filter_map(|writer| word_at(statement, writer))
        .min();
    if let Some(writer) = writer {
        let marks = encodings(&statement[writer..])
            .into_iter()
            .any(|name| ["utf8", "unicode", "utf32", "bigendianunicode"].contains(&name.as_str()));
        // Out-File without an encoding writes UTF-16 with a mark.
        let unnamed =
            statement[writer..].starts_with("out-file") && !statement[writer..].contains("-enc");
        if marks || unnamed {
            return true;
        }
    }
    redirects_to_structured(statement) || dotnet_utf8_write(statement)
}

/// Where `word` stands in `text` as a word of its own, such as a command.
fn word_at(text: &str, word: &str) -> Option<usize> {
    text.match_indices(word).map(|(at, _)| at).find(|&at| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        before.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '$'))
            && after.is_none_or(|c| !(c.is_alphanumeric() || c == '-'))
    })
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

/// Whether `statement` redirects with `>` or `>>` into a structured file,
/// or into a variable, which the command as a whole has said is one.
fn redirects_to_structured(statement: &str) -> bool {
    statement.match_indices('>').any(|(at, _)| {
        let before = statement[..at].chars().next_back();
        let rest = statement[at + 1..].trim_start_matches('>');
        // `->`, `=>` and `2>&1` are not writes to a file.
        if before.is_some_and(|c| c == '-' || c == '=') || rest.starts_with('&') {
            return false;
        }
        let target: String = rest
            .trim_start()
            .trim_start_matches(['"', '\''])
            .chars()
            .take_while(|c| !c.is_whitespace() && !"|;)\"'".contains(*c))
            .collect();
        target.starts_with('$') || names_structured(&target)
    })
}

/// Whether `statement` writes with .NET's `Encoding.UTF8`, which has a mark.
fn dotnet_utf8_write(statement: &str) -> bool {
    let writes = [
        "writealltext",
        "writealllines",
        "appendalltext",
        "streamwriter",
    ]
    .iter()
    .any(|call| statement.contains(call));
    writes && statement.contains("encoding]::utf8") && !statement.contains("encoding]::utf8n")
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
    fn other_writes_and_reads_run() {
        for command in [
            "$t | Set-Content notes.txt -Encoding UTF8",
            "Get-Content a.json -Encoding UTF8 | ConvertFrom-Json",
            "Get-Content a.json -Encoding UTF8 | Set-Content b.json",
            "Get-Content a.json | Set-Content a.json",
            "[System.IO.File]::WriteAllText('a.json', $t, (New-Object System.Text.UTF8Encoding($false)))",
            "[IO.File]::WriteAllText('a.json', $t, [Text.UTF8Encoding]::new($false))",
            "Set-Content a.json -Encoding utf8NoBOM",
            "Get-ChildItem *.json 2>&1 | Out-String",
            "Get-ChildItem *.jsonl | Out-File list.txt -Encoding ascii",
            "if ($n -gt 1) { 'a' -> $x }; Set-Content x.json $t -Encoding ASCII",
        ] {
            assert_eq!(hazard(command), None, "{command}");
        }
    }
}
