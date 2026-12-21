use super::*;
use flate2::read::GzDecoder;
use http_body_util::BodyExt;
use std::io::Read;

#[tokio::test]
async fn shared_assets_negotiate_gzip_and_revalidate_without_user_data() {
    for file in [
        "evolution.js",
        "evolution.css",
        "models.css",
        "models.js",
        "chat.js",
        "portal-settings.js",
        "styles.css",
        "i18n.js",
        "portal-theme.js",
        "portal.css",
        "portal-orbit.svg",
        "portal-auth.js",
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_ENCODING, "gzip;q=0, br".parse().unwrap());
        let raw = serve(file, &headers).unwrap();
        assert!(!raw.headers().contains_key(header::CONTENT_ENCODING));
        let tag = raw.headers()[header::ETAG].clone();
        let raw = raw.into_body().collect().await.unwrap().to_bytes();
        headers.insert(header::ACCEPT_ENCODING, "br, GZip;q=0.8".parse().unwrap());
        let compressed = serve(file, &headers).unwrap();
        assert_eq!(compressed.headers()[header::CONTENT_ENCODING], "gzip");
        assert_eq!(compressed.headers()[header::VARY], "Accept-Encoding");
        let encoded = compressed.into_body().collect().await.unwrap().to_bytes();
        let mut decoded = Vec::new();
        GzDecoder::new(&encoded[..])
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(raw.len(), decoded.len());
        assert!(raw[..] == decoded);
        assert!(encoded.len() < raw.len());
        headers.insert(header::IF_NONE_MATCH, tag);
        let hit = serve(file, &headers).unwrap();
        assert_eq!(hit.status(), StatusCode::NOT_MODIFIED);
        assert!(
            hit.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .is_empty()
        );
    }
    assert!(serve("portal-settings.html", &HeaderMap::new()).is_none());
    assert!(serve("../pets/girl-mint.jpg", &HeaderMap::new()).is_none());
}

#[tokio::test]
async fn all_companion_sprites_available_outside_the_javascript_bundle() {
    let mut tags = std::collections::HashSet::new();
    for pet in ["mint", "ember", "night", "tide", "chip", "cotton"] {
        for pose in ["", "-gen", "-poses"] {
            let res = serve(&format!("girl-{pet}{pose}.jpg"), &HeaderMap::new()).unwrap();
            assert_eq!(res.headers()[header::CONTENT_TYPE], "image/jpeg");
            assert!(tags.insert(res.headers()[header::ETAG].clone()));
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            assert!(bytes.starts_with(b"\xff\xd8\xff"));
        }
    }
    for file in ["chat.js", "portal-settings.js"] {
        let bytes = serve(file, &HeaderMap::new())
            .unwrap()
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        assert!(!String::from_utf8_lossy(&bytes).contains("base64,/9j/"));
    }
}
