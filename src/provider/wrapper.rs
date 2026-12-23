//! Conservative parsing of the static shell wrappers package managers install.

/// One word from a shell line, with quotes removed.
struct Token {
    text: String,
    quoted: bool,
}

/// Reads a single-quoted string body up to the closing quote.
fn read_single(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    text: &mut String,
) -> Option<()> {
    loop {
        let next = chars.next()?;
        if next == '\'' {
            return Some(());
        }
        text.push(next);
    }
}

/// Reads a double-quoted string body up to the closing quote.
fn read_double(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    text: &mut String,
) -> Option<()> {
    loop {
        let next = chars.next()?;
        if next == '"' {
            return Some(());
        }
        if next != '\\' {
            text.push(next);
            continue;
        }
        let escaped = chars.next()?;
        if !matches!(escaped, '"' | '\\' | '$' | '`') {
            return None;
        }
        text.push(escaped);
    }
}

/// Splits one shell statement into words, rejecting shell control operators.
fn shell_tokens(line: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        while chars.peek().is_some_and(|ch| ch.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut text = String::new();
        let mut quoted = false;
        let mut any = false;
        while let Some(&ch) = chars.peek() {
            if ch.is_whitespace() {
                break;
            }
            match ch {
                '\'' => {
                    quoted = true;
                    any = true;
                    chars.next();
                    read_single(&mut chars, &mut text)?;
                }
                '"' => {
                    quoted = true;
                    any = true;
                    chars.next();
                    read_double(&mut chars, &mut text)?;
                }
                '\\' => {
                    chars.next();
                    text.push(chars.next()?);
                    any = true;
                }
                ';' | '|' | '&' | '>' | '<' | '(' | ')' | '{' | '}' => return None,
                _ => {
                    text.push(ch);
                    any = true;
                    chars.next();
                }
            }
        }
        if !any {
            return None;
        }
        tokens.push(Token { text, quoted });
    }
    Some(tokens)
}

/// True for `NAME=value` with a shell identifier.
fn is_assignment(token: &str) -> bool {
    let Some((name, _value)) = token.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// True for `NAME=value` with a shell identifier and no whitespace.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn valid_assignment(word: &str) -> bool {
    is_assignment(word)
}

/// True when one shell line only assigns environment variables.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn is_shell_assignment(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    if first == "export" {
        let rest: Vec<&str> = words.collect();
        return !rest.is_empty() && rest.iter().all(|word| valid_assignment(word));
    }
    valid_assignment(first) && words.next().is_none()
}

/// Parses `(VAR=value)* exec <absolute path> "$@"`, the only command a wrapper may run.
fn statement_target(line: &str) -> Option<String> {
    let tokens = shell_tokens(line)?;
    let mut index = 0;
    while index < tokens.len() && is_assignment(&tokens[index].text) {
        index += 1;
    }
    if tokens.get(index)?.text != "exec" {
        return None;
    }
    let target = tokens.get(index + 1)?;
    let args = tokens.get(index + 2)?;
    if tokens.len() != index + 3 || args.text != "$@" || !args.quoted {
        return None;
    }
    if !target.text.starts_with('/')
        || target.text.chars().any(|ch| {
            ch.is_control()
                || matches!(
                    ch,
                    '$' | '`'
                        | '\\'
                        | ';'
                        | '|'
                        | '&'
                        | '>'
                        | '<'
                        | '('
                        | ')'
                        | '{'
                        | '}'
                        | '*'
                        | '?'
                        | '['
                        | ']'
                        | '~'
                )
        })
    {
        return None;
    }
    Some(target.text.clone())
}

/// True when a comment or statement continues onto the next shell line.
fn has_continuation(line: &str) -> bool {
    line.trim_end().ends_with('\\')
}

/// Extracts the absolute target of a Homebrew command wrapper.
#[cfg(any(target_os = "macos", test))]
pub(super) fn macos_wrapper_target(text: &str) -> Option<String> {
    if text.contains('\r') {
        return None;
    }
    let mut lines = text.lines();
    let shebang = lines.next()?;
    if !matches!(shebang, "#!/bin/bash" | "#!/bin/sh") {
        return None;
    }
    let mut target = None;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            if has_continuation(trimmed) {
                return None;
            }
            continue;
        }
        if has_continuation(line) || target.is_some() {
            return None;
        }
        target = Some(statement_target(trimmed)?);
    }
    target
}

/// Extracts the absolute target of a Linux static shell launcher.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
pub(super) fn linux_wrapper_target(text: &str) -> Option<String> {
    if text.contains('\r') {
        return None;
    }
    let mut lines = text.lines();
    let shebang = lines.next()?;
    let mut parts = shebang.strip_prefix("#!")?.split_whitespace();
    let interpreter = parts.next()?;
    let program = std::path::Path::new(interpreter).file_name()?.to_str()?;
    if !matches!(program, "sh" | "bash") {
        return None;
    }
    if parts.next().is_some_and(|arg| !matches!(arg, "-e" | "-eu")) {
        return None;
    }
    let mut target = None;
    for line in lines {
        let stripped = line.trim();
        if stripped.is_empty() {
            continue;
        }
        if stripped.starts_with('#') {
            if has_continuation(stripped) {
                return None;
            }
            continue;
        }
        if has_continuation(line) {
            return None;
        }
        if is_shell_assignment(stripped) {
            continue;
        }
        if target.is_some() {
            return None;
        }
        target = Some(statement_target(stripped)?);
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_homebrew_command_wrapper() {
        let text = "#!/bin/bash\nexec /opt/homebrew/Caskroom/antigravity-cli/1.6.1-abc/antigravity \"$@\"\n";
        assert_eq!(
            macos_wrapper_target(text).as_deref(),
            Some("/opt/homebrew/Caskroom/antigravity-cli/1.6.1-abc/antigravity")
        );
    }

    #[test]
    fn reads_environment_prefix_quotes_and_comments() {
        let text = "#!/bin/bash\n# generated by brew\nAGY_CLI_DISABLE_AUTO_UPDATE=\"true\" exec \"/opt/homebrew/Caskroom/antigravity-cli/1.6.1,123/Antigravity CLI\" \"$@\"\n";
        assert_eq!(
            macos_wrapper_target(text).as_deref(),
            Some("/opt/homebrew/Caskroom/antigravity-cli/1.6.1,123/Antigravity CLI")
        );
    }

    #[test]
    fn rejects_unsafe_or_unusual_homebrew_wrappers() {
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec /a/b \"$@\" extra\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\necho hi\nexec /a/b \"$@\"\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec /a/$HOME/b \"$@\"\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec relative/path \"$@\"\n"),
            None
        );
        assert_eq!(macos_wrapper_target("#!/bin/zsh\nexec /a/b \"$@\"\n"), None);
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\r\nexec /a/b \"$@\"\r\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec /a/b \"$@\"\nexec /c/d \"$@\"\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\n# comment \\\nexec /a/b \"$@\"\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec /a/b \"$@\" ; true\n"),
            None
        );
        assert_eq!(macos_wrapper_target("#!/bin/bash\nexec /a/b \"$@\n"), None);
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nf() { exec /a/b \"$@\"; }\n"),
            None
        );
        assert_eq!(
            macos_wrapper_target("#!/bin/bash\nexec /a/b; \"$@\"\n"),
            None
        );
    }

    #[test]
    fn reads_a_linux_shell_wrapper_past_environment_lines() {
        let text = "#!/bin/sh\n# generated\nexport PATH=/usr/local/bin:$PATH\nFOO=bar\nexec /opt/antigravity/agy \"$@\"\n";
        assert_eq!(
            linux_wrapper_target(text).as_deref(),
            Some("/opt/antigravity/agy")
        );
    }

    #[test]
    fn reads_a_linux_wrapper_with_an_environment_prefix() {
        let text = "#!/bin/sh\nAGY_CLI_DISABLE_AUTO_UPDATE='true' exec \"/opt/agy dir/antigravity\" \"$@\"\n";
        assert_eq!(
            linux_wrapper_target(text).as_deref(),
            Some("/opt/agy dir/antigravity")
        );
    }

    #[test]
    fn rejects_a_linux_wrapper_with_extra_commands() {
        assert_eq!(
            linux_wrapper_target("#!/bin/sh\nexec /a/b \"$@\"\necho done\n"),
            None
        );
        assert_eq!(
            linux_wrapper_target("#!/usr/bin/env python\nexec /a/b \"$@\"\n"),
            None
        );
    }
}
