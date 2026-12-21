// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
use exoharness_benchmark::audio_match;
use std::{path::Path, process::Command};

fn media(path: &Path, options: &[&str]) {
    assert!(
        Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error"])
            .args(options)
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
}

#[tokio::test]
async fn reencoded_song_matches_but_excerpt_and_different_performance_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    media(
        &file("song.mp3"),
        &[
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=color=pink:seed=128:d=8:r=44100",
            "-b:a",
            "192k",
        ],
    );
    for (name, filter, expected) in [
        ("same.mp4", "adelay=32:all=1", true),
        ("other.mp4", "areverse", false),
        ("short.mp4", "atrim=end=5", false),
        ("muted.mp4", "volume=0", false),
    ] {
        media(
            &file(name),
            &[
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=64x64:r=2:d=8",
                "-i",
                file("song.mp3").to_str().unwrap(),
                "-af",
                filter,
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
                "-shortest",
            ],
        );
        let result = audio_match::compare(&file("song.mp3"), &file(name))
            .await
            .unwrap();
        assert_eq!(result["matched"], expected, "{name} {result}");
        assert_eq!(result["correlations"].as_array().unwrap().len(), 5);
    }
    assert!(
        audio_match::compare(&file("missing"), &file("same.mp4"))
            .await
            .is_err()
    );
}
