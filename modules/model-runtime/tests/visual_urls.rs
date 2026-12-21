// SPDX-License-Identifier: AGPL-3.0-only
#![cfg(unix)]
#[allow(dead_code)]
mod support;
use exoharness_configuration::{Models, local_endpoint};
use exoharness_model_runtime::{
    CancellationToken, ErrorKind, Message, ModelRuntime, RuntimePolicy, TextSink, Tool, ToolChoice,
    VisualInput, VisualUrl,
};
use serde_json::json;
use std::{env, future::Future, pin::Pin, sync::Arc};

#[derive(Default)]
struct Sink(String);
impl TextSink for Sink {
    fn push<'a>(
        &'a mut self,
        text: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), ()>> + Send + 'a>> {
        self.0.push_str(text);
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn visual_modes_reject_unsupported_sources_before_dispatch() {
    let f = support::Fixture::new(
        "openai_compatible",
        support::server::Reply::json(support::server::answer()),
        RuntimePolicy::default(),
    )
    .await;
    let mut model = f.models.catalog()["models"][0].clone();
    model["image_input"] = json!(true);
    f.models.save_model(model, None).unwrap();
    for (message, source) in [
        (1, VisualUrl::Video("https://example.test/file.mp4".into())),
        (1, VisualUrl::Image("data:image/png;base64,abcd".into())),
        (1, VisualUrl::Image("file:///tmp/image.png".into())),
        (
            1,
            VisualUrl::Image("https://user:pass@example.test/file.png".into()),
        ),
        (0, VisualUrl::Image("https://example.test/file.png".into())),
    ] {
        let result = f
            .runtime
            .stream_with_visuals(
                "llm",
                f.models.revision(),
                support::request(),
                CancellationToken::new(),
                &mut Sink::default(),
                Some(VisualInput {
                    message,
                    urls: vec![source],
                }),
            )
            .await;
        assert_eq!(result.unwrap_err().kind, ErrorKind::InvalidRequest);
    }
    assert!(f.server.state.received.lock().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "requires a local OpenAI compatible model and two operator-supplied test URLs"]
async fn local_visual_urls() {
    use std::os::unix::fs::PermissionsExt;
    let base = env::var("EXOHARNESS_TEST_LLM_BASE").unwrap();
    assert!(local_endpoint(&base));
    let id = env::var("EXOHARNESS_TEST_LLM_ID").unwrap();
    let key = env::var("EXOHARNESS_TEST_LLM_KEY").ok();
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let models = Arc::new(Models::initialize(root.path()).unwrap());
    models.save_configuration(json!({"name":"loopback","api":"openai_compatible","base_url":base,"enabled":true}),json!({"name":"test","provider":"loopback","model_id":id,"display_name":"Test","enabled":true,"thinking":"medium","max_tokens":1024,"image_input":true,"video_input":true}),key.as_deref(),None).unwrap();
    let runtime = ModelRuntime::new(models.clone(), RuntimePolicy::default()).unwrap();
    for (source, prompt, check) in [
        (
            VisualUrl::Image(env::var("EXOHARNESS_TEST_IMAGE_URL").unwrap()),
            "用一句话概括图片内容及排列方式。",
            "EXOHARNESS_TEST_IMAGE_EXPECT",
        ),
        (
            VisualUrl::Video(env::var("EXOHARNESS_TEST_VIDEO_URL").unwrap()),
            "用一句话说明视频主体及从开头到结尾的变化。",
            "EXOHARNESS_TEST_VIDEO_EXPECT",
        ),
    ] {
        let mut req = support::request();
        req.messages = vec![Message::User {
            text: prompt.into(),
        }];
        req.tools.push(Tool {
            name: "calculate".into(),
            description: "Perform arithmetic".into(),
            input_schema: json!({"type":"object","properties":{}}),
        });
        req.tool_choice = ToolChoice::Auto;
        req.output_token_limit = 1024;
        let mut sink = Sink::default();
        let result = runtime
            .stream_with_visuals(
                "test",
                models.revision(),
                req,
                CancellationToken::new(),
                &mut sink,
                Some(VisualInput {
                    message: 0,
                    urls: vec![source],
                }),
            )
            .await
            .unwrap();
        assert!(!sink.0.is_empty());
        assert_eq!(sink.0, result.text);
        println!(
            "{check} input {:?}, output {:?}",
            result.usage.input_tokens, result.usage.output_tokens
        );
        let expected = env::var(check).unwrap();
        assert!(!expected.is_empty() && result.text.contains(&expected));
    }
}

#[tokio::test]
async fn multipart_never_promotes_untrusted_references_or_silently_changes_transport() {
    let f = support::Fixture::new(
        "openai_compatible",
        support::server::Reply::json(support::server::answer()),
        RuntimePolicy::default(),
    )
    .await;
    let mut model = f.models.catalog()["models"][0].clone();
    let file = |size, kind: &str| VisualUrl::ImageFile {
        file: tempfile::tempfile().unwrap(),
        size,
        mime_type: kind.into(),
    };
    for (transport, enabled, source) in [
        ("signed_url", true, file(4, "image/png")),
        (
            "signed_url",
            true,
            VisualUrl::Image("attachment://photo".into()),
        ),
        (
            "multipart",
            true,
            VisualUrl::Image("https://example.test/file.jpg".into()),
        ),
        (
            "multipart",
            true,
            VisualUrl::Image("attachment://file_0".into()),
        ),
        ("multipart", false, file(4, "image/png")),
        ("multipart", true, file(0, "image/jpeg")),
        ("multipart", true, file(5 * 1024 * 1024 + 1, "image/jpeg")),
        ("multipart", true, file(4, "video/mp4")),
    ] {
        model["image_input"] = json!(enabled);
        model["image_transport"] = json!(transport);
        f.models.save_model(model.clone(), None).unwrap();
        let result = f
            .runtime
            .stream_with_visuals(
                "llm",
                f.models.revision(),
                support::request(),
                CancellationToken::new(),
                &mut Sink::default(),
                Some(VisualInput {
                    message: 1,
                    urls: vec![source],
                }),
            )
            .await;
        assert_eq!(result.unwrap_err().kind, ErrorKind::InvalidRequest);
    }
    assert_eq!(f.server.count(), 0);
}
