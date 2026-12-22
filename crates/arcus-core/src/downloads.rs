use std::path::{Path, PathBuf};

/// Where a download named `suggested` by its server goes in `folder`: only the last part of the name counts,
/// so a server can't reach another folder, and a file already there is never replaced.
pub fn destination(folder: &Path, suggested: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let last = suggested.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last.chars().filter(|c| !c.is_control() && !r#"<>:"|?*"#.contains(*c)).collect();
    // A leading dot would hide the file.
    let name = match clean.trim().trim_start_matches('.').trim() {
        "" => "download",
        name => name,
    };
    let first = folder.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|n| folder.join(format!("{stem} ({n}){extension}")))
        .find(|path| !taken(path))
        .expect("an endless range always has a free name")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(suggested: &str, taken: &[&str]) -> String {
        let folder = Path::new("downloads");
        let path = destination(folder, suggested, |path| taken.iter().any(|name| folder.join(name) == path));
        assert_eq!(path.parent(), Some(folder));
        path.file_name().unwrap().to_str().unwrap().to_owned()
    }

    #[test]
    fn stays_in_the_folder() {
        assert_eq!(name("../../.bashrc", &[]), "bashrc");
        assert_eq!(name("..\\..\\evil.exe", &[]), "evil.exe");
        assert_eq!(name("..", &[]), "download");
        assert_eq!(name("", &[]), "download");
    }

    #[test]
    fn never_replaces_a_file() {
        assert_eq!(name("a.pdf", &["a.pdf", "a (2).pdf"]), "a (3).pdf");
        assert_eq!(name("notes", &["notes"]), "notes (2)");
    }
}
