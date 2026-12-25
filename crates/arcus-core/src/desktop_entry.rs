//! `arcus.desktop`, by which a Linux desktop knows Arcus.

/// The entry without the quotes around its program, or nothing when it is fine as it is. Quotes are allowed there, but
/// xdg-utils takes them for a part of the name: it finds no program, and links open in another browser.
pub fn repaired(entry: &str) -> Option<String> {
    let mut changed = false;
    let lines: Vec<String> = entry
        .lines()
        .map(|line| match without_quotes(line) {
            Some(line) => {
                changed = true;
                line
            }
            None => line.to_owned(),
        })
        .collect();
    changed.then(|| lines.join("\n") + "\n")
}

/// Only for a path that means the same without them.
fn without_quotes(line: &str) -> Option<String> {
    let (program, rest) = line.strip_prefix("Exec=\"")?.split_once('"')?;
    let is_plain = !program.is_empty() && program.chars().all(|letter| letter.is_alphanumeric() || "/._-+".contains(letter));
    is_plain.then(|| format!("Exec={program}{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_quotes_that_do_nothing_go() {
        let entry = "[Desktop Entry]\nName=Arcus\nExec=\"/home/me/.local/lib/arcus/arcus\" %U\nIcon=arcus\n";
        let plain = "[Desktop Entry]\nName=Arcus\nExec=/home/me/.local/lib/arcus/arcus %U\nIcon=arcus\n";
        assert_eq!(repaired(entry).as_deref(), Some(plain));
        assert_eq!(repaired(plain), None);
        assert_eq!(repaired("Exec=\"/home/my folder/arcus\" %U\n"), None);
    }
}
