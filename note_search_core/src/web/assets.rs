//! Libraries and fonts of the web page, built in so that it works offline.
//! See `static/vendor/LICENSES.txt`. The version is part of each name, so
//! browsers can keep the files for good.

use axum::{
    extract::Path,
    http::{header, StatusCode},
    response::IntoResponse,
};

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("static/vendor/", $name)))),*]
    };
}

const FILES: &[(&str, &[u8])] = files![
    "marked-15.0.12.min.js",
    "purify-3.5.2.min.js",
    "d3-7.9.2.min.js",
    "highlight-11.13.0.min.js",
    "pico-2.1.1.min.css",
    "inter-5.3.2-latin.woff2",
    "inter-5.3.2-latin-ext.woff2",
    "jetbrains-mono-5.3.1-latin.woff2",
    "jetbrains-mono-5.3.1-latin-ext.woff2",
    "LICENSES.txt",
];

pub async fn handler(Path(name): Path<String>) -> impl IntoResponse {
    let Some((_, content)) = FILES.iter().find(|(file, _)| *file == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let kind = match name.rsplit('.').next() {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("woff2") => "font/woff2",
        _ => "text/plain; charset=utf-8",
    };
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
    ];
    (headers, *content).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    #[test]
    fn test_page_loads_only_built_in_files() {
        let page = include_str!("static/index.html");
        let loaded = Regex::new(r#"(?:<script[^>]* src=|<link[^>]* href=|url\()"([^"]+)""#).unwrap();
        let urls: Vec<&str> = loaded.captures_iter(page).map(|c| c.get(1).unwrap().as_str()).collect();
        assert_eq!(urls.len(), FILES.len() - 1); // without the licenses
        for url in urls {
            let name = url.strip_prefix("/static/").unwrap_or_else(|| panic!("{url} is not built in"));
            assert!(FILES.iter().any(|(file, _)| *file == name), "{name}");
        }
    }
}
