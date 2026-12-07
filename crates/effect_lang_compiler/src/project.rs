//! What a file's place in its package decides. Every host computes it here, so that the content
//! mapper, the Vite plugin and the command line give a file the same service keys.

/// The prefix of the service keys and schema identifiers of the file at the absolute path
/// `file`: the `name` of the nearest `package.json` above it, then the file's path from that
/// directory without its extension, as in `@acme/users/src/users`. Without a `name`, the prefix
/// is the path alone; without a `package.json`, the file name alone. `read` returns the text of a
/// file, or `None` when there is none. `file` may use `/` or `\` as separators.
pub fn key_base(file: &str, read: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let sep = if file.contains('/') { '/' } else { '\\' };
    let parts: Vec<&str> = file.split(['/', '\\']).collect();
    let stem = |part: &str| part.strip_suffix(".effect").unwrap_or(part).to_string();
    for dir_len in (1..parts.len()).rev() {
        let dir = parts[..dir_len].join(&sep.to_string());
        let Some(manifest) = read(&format!("{dir}{sep}package.json")) else {
            continue;
        };
        let mut path: Vec<String> = parts[dir_len..].iter().map(|p| p.to_string()).collect();
        if let Some(last) = path.last_mut() {
            *last = stem(last);
        }
        let name = crate::format::config::json_string(&manifest, "name").filter(|n| !n.is_empty());
        return name.into_iter().chain(path).collect::<Vec<_>>().join("/");
    }
    stem(parts.last().copied().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(file: &str, files: &[(&str, &str)]) -> String {
        key_base(file, &mut |p| {
            files
                .iter()
                .find(|(n, _)| *n == p)
                .map(|(_, t)| t.to_string())
        })
    }

    #[test]
    fn package_name_then_path() {
        let files = [("/p/package.json", r#"{ "name": "@acme/users" }"#)];
        assert_eq!(base("/p/src/users.effect", &files), "@acme/users/src/users");
    }

    #[test]
    fn nearest_package_without_a_name() {
        let files = [
            ("/p/package.json", r#"{ "name": "outer" }"#),
            ("/p/tools/package.json", r#"{ "private": true }"#),
        ];
        assert_eq!(base("/p/tools/seed.effect", &files), "seed");
        assert_eq!(base("/p/a/b.effect", &files), "outer/a/b");
    }

    #[test]
    fn no_package() {
        assert_eq!(base("/tmp/x/run.effect", &[]), "run");
    }

    #[test]
    fn windows_paths() {
        let files = [(r"C:\p\package.json", r#"{ "name": "app" }"#)];
        assert_eq!(base(r"C:\p\src\a.effect", &files), "app/src/a");
    }
}
