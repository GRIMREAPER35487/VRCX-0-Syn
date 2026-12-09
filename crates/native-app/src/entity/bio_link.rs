//! Bio links (`linkHost`, `linkPath`, `BioLinkFavicon`): what the app shows
//! for a profile or group link, fed to the kit's `entity_link_fact_row`.

use vrcx_0_native_kit::entity_dialog::LinkFact;

/// A link as a [`LinkFact`].
pub fn fact(link: &str) -> LinkFact {
    LinkFact {
        link: link.to_string(),
        host: link_host(link),
        path: link_path(link),
        favicon: favicon_url(link),
        monochrome: monochrome_favicon(link),
    }
}

/// A link's host without `www.` (`linkHost`), or the link itself when it
/// does not parse.
pub fn link_host(link: &str) -> String {
    match url::Url::parse(link) {
        Ok(url) => host_without_www(&url),
        Err(_) => link.to_string(),
    }
}

/// A URL's `host[:port]` without a leading `www.`.
fn host_without_www(url: &url::Url) -> String {
    let host = url.host_str().unwrap_or_default();
    let host = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    host.strip_prefix("www.")
        .map(str::to_string)
        .unwrap_or(host)
}

/// A link's path and query, `/` alone dropped, cut to 14 characters and
/// `…` past 18 (`linkPath`).
pub fn link_path(link: &str) -> String {
    let Ok(url) = url::Url::parse(link) else {
        return String::new();
    };
    let mut path = url.path().to_string();
    if let Some(query) = url.query().filter(|q| !q.is_empty()) {
        path.push('?');
        path.push_str(query);
    }
    if path == "/" {
        path.clear();
    }
    let units: Vec<u16> = path.encode_utf16().collect();
    if units.len() > 18 {
        format!("{}\u{2026}", String::from_utf16_lossy(&units[..14]))
    } else {
        path
    }
}

/// `BioLinkFavicon`'s source: DuckDuckGo's icon for the link's host
/// (`twitter.com` as `x.com`), or none when the link does not parse.
pub fn favicon_url(link: &str) -> Option<String> {
    let host = favicon_host(link)?;
    (!host.is_empty()).then(|| format!("https://icons.duckduckgo.com/ip2/{host}.ico"))
}

/// `faviconHost` with `FAVICON_HOST_ALIASES` applied.
fn favicon_host(link: &str) -> Option<String> {
    let host = host_without_www(&url::Url::parse(link).ok()?);
    Some(match host.as_str() {
        "twitter.com" | "mobile.twitter.com" => "x.com".to_string(),
        _ => host,
    })
}

/// `MONOCHROME_FAVICON_HOSTS`: favicons the web turns white in dark mode
/// (`dark:opacity-85 dark:brightness-0 dark:invert`).
pub fn monochrome_favicon(link: &str) -> bool {
    favicon_host(link).as_deref() == Some("github.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_show_host_and_a_short_path() {
        assert_eq!(link_host("https://www.twitter.com/name"), "twitter.com");
        assert_eq!(link_host("not a url"), "not a url");
        assert_eq!(link_path("https://a.com/"), "");
        assert_eq!(link_path("https://a.com/abc?x=1"), "/abc?x=1");
        assert_eq!(
            link_path("https://a.com/a-very-long-path-name"),
            "/a-very-long-p\u{2026}"
        );
        assert_eq!(
            favicon_url("https://twitter.com/x").as_deref(),
            Some("https://icons.duckduckgo.com/ip2/x.com.ico")
        );
        assert_eq!(favicon_url("nope"), None);
        assert!(monochrome_favicon("https://www.github.com/vrcx-team"));
        assert!(!monochrome_favicon("https://gitlab.com/x"));
    }
}
