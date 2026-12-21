use super::*;
use image::GenericImageView;

#[test]
fn preview_reduces_large_avatars_and_keeps_alpha() {
    let input = include_bytes!("../../../../web/agent-avatars-v1.jpg");
    let out = thumbnail(input).unwrap();
    assert_eq!(preview_response(out.clone()).0, "image/jpeg");
    assert_eq!(
        image::load_from_memory(&out).unwrap().dimensions(),
        (192, 192)
    );
    assert!(out.len() < input.len() / 3);
    assert!(thumbnail(&out).is_none());
    let mut png = Cursor::new(Vec::new());
    let portrait = image::RgbaImage::from_fn(640, 480, |x, y| {
        image::Rgba([x as u8, y as u8, (x * y) as u8, 120])
    });
    portrait
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let out = thumbnail(png.get_ref()).unwrap();
    assert_eq!(preview_response(out.clone()).0, "image/png");
    assert!(image::load_from_memory(&out).unwrap().color().has_alpha());
    assert!(thumbnail(&vec![0; 50000]).is_none());
}

#[test]
fn previews_do_not_cross_router_boundaries_and_expire() {
    let cache = PreviewCache::default();
    for index in 0..65 {
        cache.insert(index.to_string(), &[index]);
    }
    assert_eq!(cache.get("0"), None);
    assert_eq!(cache.get("64"), Some(vec![64]));
    assert_eq!(PreviewCache::default().get("64"), None);
}
