//! Names the service that a project's history is connected to.
use percent_encoding::percent_decode_str;

/// The name of the service at `address`, which can hold a name and password.
/// None of them ever comes out: when it isn't clear where they end, there is
/// no answer. A folder on this computer isn't a service either.
pub(super) fn connection(address: &str) -> Option<String> {
    let (server, path) = match address.trim().split_once("://") {
        Some((scheme, rest)) => {
            let scheme = scheme.to_ascii_lowercase();
            if !["https", "http", "ssh", "git", "git+ssh"].contains(&scheme.as_str()) {
                return None;
            }
            rest.split_at(rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len()))
        }
        // The short form for SSH, not `C:\folder` or `program::address`.
        None => address
            .trim()
            .split_once(':')
            .filter(|(server, path)| server.len() > 1 && !path.starts_with(':'))?,
    };
    if path.contains('@') {
        return None;
    }
    let server = server.rsplit('@').next()?;
    let host = server.split(':').next()?.to_ascii_lowercase();
    if host.is_empty() || host.contains(|c: char| !c.is_ascii_alphanumeric() && !".-".contains(c)) {
        return None;
    }
    let path = path.split(['?', '#']).next()?;
    let names: Vec<String> = path
        .split('/')
        .filter(|name| !name.is_empty())
        .map(|name| {
            let name = percent_decode_str(name).decode_utf8_lossy();
            name.chars().filter(|c| !c.is_control()).collect()
        })
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let azure = |company: &str, name: &str| format!("Azure DevOps ({company} / {name})");
    let company = host.strip_suffix(".visualstudio.com");
    let known = match (host.as_str(), &names[..]) {
        ("github.com" | "www.github.com" | "ssh.github.com", [owner, name]) => {
            let name = name.strip_suffix(".git").unwrap_or(name);
            Some(format!("GitHub ({owner} / {name})"))
        }
        ("ssh.dev.azure.com" | "vs-ssh.visualstudio.com", ["v3", company, _, name]) => {
            Some(azure(company, name))
        }
        ("dev.azure.com", [company, .., "_git", name]) => Some(azure(company, name)),
        (_, [.., "_git", name]) => company.map(|company| azure(company, name)),
        _ => None,
    };
    Some(known.unwrap_or(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_never_shows_a_name_or_password() {
        let field = Some("Azure DevOps (contoso / field-guides)");
        for (address, expected) in [
            (
                "https://kim:secret@dev.azure.com/contoso/_git/field-guides",
                field,
            ),
            (
                "https://contoso@dev.azure.com/contoso/Support%20docs/_git/field-guides",
                field,
            ),
            (
                "git@ssh.dev.azure.com:v3/contoso/Support/field-guides",
                field,
            ),
            (
                "https://contoso.visualstudio.com/DefaultCollection/Support/_git/field-guides",
                field,
            ),
            (
                "contoso@vs-ssh.visualstudio.com:v3/contoso/Support/field-guides",
                field,
            ),
            (
                "https://github.com/kim/handbook.git",
                Some("GitHub (kim / handbook)"),
            ),
            (
                "https://secret@github.com/kim/handbook/",
                Some("GitHub (kim / handbook)"),
            ),
            (
                "git@github.com:kim/handbook.git",
                Some("GitHub (kim / handbook)"),
            ),
            (
                "ssh://git@GitHub.com:22/kim/handbook.git",
                Some("GitHub (kim / handbook)"),
            ),
            (
                "https://github.com/kim/handbook?token=secret",
                Some("GitHub (kim / handbook)"),
            ),
            (
                "https://kim:secret@git.example.com:8443/secret/docs.git",
                Some("git.example.com"),
            ),
            ("https://github.com/secret", Some("github.com")),
            // A character in the password that should have been encoded.
            ("https://kim:sec/ret@github.com/kim/handbook", None),
            ("https://kim:sec?ret@github.com/kim/handbook", None),
            ("https://kim:sec#ret@github.com/kim/handbook", None),
            ("kim:secret@github.com:kim/handbook", None),
            // Folders and programs aren't services.
            ("/srv/history/docs.git", None),
            ("../docs.git", None),
            (r"C:\history\docs", None),
            ("file:///srv/history/docs.git", None),
            ("ext::sh -c secret", None),
            ("", None),
        ] {
            assert_eq!(connection(address).as_deref(), expected, "{address}");
        }
    }
}
