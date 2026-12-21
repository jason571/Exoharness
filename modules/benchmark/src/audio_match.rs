// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only

//! Bounded comparison of original and remuxed audio. No waveform in reports.
use crate::{Result, ensure, evidence};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

const RATE: usize = 4000;
const MAX_SECONDS: usize = 600;
const LAG: usize = RATE / 10;

async fn decode(path: &Path) -> Result<Vec<i16>> {
    evidence::no_links(path)?;
    ensure(path.is_file(), "Missing media file")?;
    let mut command = tokio::process::Command::new("ffmpeg");
    command
        .args([
            "-nostdin",
            "-v",
            "quiet",
            "-xerror",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ])
        .arg(path.canonicalize()?)
        .args([
            "-map",
            "0:a:0",
            "-vn",
            "-t",
            &(MAX_SECONDS + 1).to_string(),
            "-ac",
            "1",
            "-ar",
            "4000",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(45), command.output())
        .await
        .map_err(|_| crate::Error::Invalid("Audio comparison timed out".into()))??;
    ensure(
        output.status.success()
            && (2 * RATE..=MAX_SECONDS * 2 * RATE).contains(&output.stdout.len()),
        "Audio comparison requires 1–600 seconds of decodable audio",
    )?;
    Ok(output
        .stdout
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

fn correlation(a: &[i16], b: &[i16]) -> f64 {
    let (mut dot, mut left, mut right) = (0i64, 0i64, 0i64);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (i64::from(x), i64::from(y));
        dot += x * y;
        left += x * x;
        right += y * y;
    }
    if left == 0 || right == 0 {
        return 0.0;
    }
    dot as f64 / (left as f64 * right as f64).sqrt()
}

pub async fn compare(source: &Path, video: &Path) -> Result<Value> {
    let a = decode(source).await?;
    let b = decode(video).await?;
    let delta = a.len().abs_diff(b.len()) as f64 / RATE as f64;
    let common = a.len().min(b.len()) - 2 * LAG;
    let window = (common / 5).min(5 * RATE);
    let mut scores = Vec::new();
    // Scan the encoder delay on a short excerpt, then score a longer window.
    for k in 0..5 {
        let start = LAG + (common - window) * (2 * k + 1) / 10;
        let n = window.min(RATE / 2);
        let best = (start - LAG..=start + LAG)
            .map(|pos| (pos, correlation(&a[start..start + n], &b[pos..pos + n])))
            .max_by(|l, r| l.1.total_cmp(&r.1))
            .expect("nonempty lag window")
            .0;
        scores.push(correlation(
            &a[start..start + window],
            &b[best..best + window],
        ));
    }
    Ok(
        json!({"duration_delta_seconds":delta,"correlations":scores,"matched":delta<1.0 && scores.iter().all(|s|*s>0.85)}),
    )
}
