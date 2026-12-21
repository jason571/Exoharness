// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Structural clues for an explicitly requested annual series. A matching
//! row is never an attestation of the subject, units or authority of a page.
use regex::Regex;
use std::sync::LazyLock;

static ANNUAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)逐年|年度|每年|按年|历年|各年|\b(annual(ly)?|yearly|each year|by year|per year)\b",
    )
    .unwrap()
});
static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^0-9])([12][0-9]{3})\s*年?\s*(?:到|至|[-–—~～]|to|through)\s*([12][0-9]{3})(?:$|[^0-9])").unwrap()
});
// Accept a vertical table or a sequence of ISO-dated CSV observations
// flattened onto a single line by a retrieval provider.
static ROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b([12][0-9]{3})(-[01][0-9]-[0-3][0-9])?",
        r"年?[ ]*(?::?[ ]*\||:|,|\t|：)[ \t]*",
        r"([-+−]?(?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)(?:\.[0-9]+)?%?)"
    ))
    .unwrap()
});

pub(super) fn requested(text: &str) -> Option<std::ops::RangeInclusive<u16>> {
    if !ANNUAL.is_match(text) {
        return None;
    }
    let m = RANGE.captures(text)?;
    let a: u16 = m[1].parse().ok()?;
    let b: u16 = m[2].parse().ok()?;
    (a < b && b - a < 50).then_some(a..=b)
}

pub(super) fn observations(text: &str) -> impl Iterator<Item = u16> + '_ {
    // Do not take the first month or quarter of a subannual series as the year.
    let subannual = ROW.captures_iter(text).any(|m| {
        m.get(2)
            .is_some_and(|d| !matches!(d.as_str(), "-01-01" | "-12-31"))
    });
    ROW.captures_iter(text).filter_map(move |m| {
        let end = m.get(3)?.end();
        if end < text.len() && !text[end..].starts_with([' ', '\t', '|', ',', '\r', '\n']) {
            return None;
        }
        let year = m[1].parse::<u16>().ok()?;
        let pos = m.get(1)?.start();
        if m.get(2).is_some() {
            if subannual {
                return None;
            }
        } else {
            let prefix = text[..pos].trim_end_matches([' ', '\t', '|']);
            if !prefix.is_empty() && !prefix.ends_with('\n') {
                return None;
            }
        }
        // A year header or a comma-separated list is not a measurement.
        if m.get(2).is_none() && m[3].parse::<u16>().is_ok_and(|n| n.abs_diff(year) == 1) {
            return None;
        }
        Some(year)
    })
}
