//! Fast zero-regex parsers and HTML renderers for standalone YouTube and X/Twitter embeds.

use crate::escape::push_escaped;
use crate::{OutputStyle, RenderOptions};

/// Extract a valid 11-character YouTube video ID from watch, youtu.be, shorts, or embed URLs.
pub fn extract_youtube_id(raw_url: &str) -> Option<&str> {
    let url = raw_url.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;

    // Strip optional www. or m. prefix case-insensitively
    let after_prefix = strip_prefix_ci(rest, "www.")
        .or_else(|| strip_prefix_ci(rest, "m."))
        .unwrap_or(rest);

    let candidate = if let Some(path) = strip_prefix_ci(after_prefix, "youtu.be/") {
        path.split(['?', '&', '#', '/']).next()?
    } else {
        let path = strip_prefix_ci(after_prefix, "youtube.com/")?;
        if let Some(q) = strip_prefix_ci(path, "watch?") {
            let mut found = None;
            let q_only = q.split('#').next().unwrap_or(q);
            for pair in q_only.split('&') {
                if let Some(v) = pair.strip_prefix("v=") {
                    found = Some(v);
                    break;
                }
            }
            found?
        } else if let Some(p) = strip_prefix_ci(path, "shorts/") {
            p.split(['?', '&', '#', '/']).next()?
        } else {
            let p = strip_prefix_ci(path, "embed/")?;
            p.split(['?', '&', '#', '/']).next()?
        }
    };

    if is_valid_yt_id(candidate) {
        Some(candidate)
    } else {
        None
    }
}

/// Extract `(handle, tweet_id)` from standalone x.com / twitter.com status URLs.
pub fn extract_x_status(raw_url: &str) -> Option<(&str, &str)> {
    let url = raw_url.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;

    let after_prefix = strip_prefix_ci(rest, "www.")
        .or_else(|| strip_prefix_ci(rest, "mobile."))
        .unwrap_or(rest);

    let path = strip_prefix_ci(after_prefix, "x.com/")
        .or_else(|| strip_prefix_ci(after_prefix, "twitter.com/"))?;

    let mut parts = path.split('/');
    let handle = parts.next()?;
    let status_kw = parts.next()?;
    let id_part = parts.next()?;
    if parts.next().is_some() {
        return None;
    }

    if !status_kw.eq_ignore_ascii_case("status") {
        return None;
    }
    if handle.is_empty()
        || handle.len() > 15
        || !handle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }

    let tweet_id = id_part.split('?').next()?;
    if tweet_id.is_empty() || !tweet_id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }

    Some((handle, tweet_id))
}

/// Write a privacy-enhanced (`youtube-nocookie.com`) iframe embed `<figure>`.
pub fn push_youtube_embed(
    out: &mut String,
    video_id: &str,
    title: Option<&str>,
    opts: &RenderOptions,
) {
    let display_title = match title.map(str::trim) {
        Some(t)
            if !t.is_empty() && !starts_with_ci(t, "http://") && !starts_with_ci(t, "https://") =>
        {
            t
        }
        _ => "YouTube Video",
    };

    out.push_str("<figure");
    opts.push_class_attr(
        out,
        "embed_youtube",
        Some("scribbly-embed scribbly-embed-youtube"),
        Some("scribbly-embed scribbly-embed-youtube"),
    );
    out.push_str(" data-scribbly-youtube=\"");
    out.push_str(video_id);
    if opts.output_style == OutputStyle::Semantic {
        out.push_str("\"><iframe src=\"https://www.youtube-nocookie.com/embed/");
    } else {
        out.push_str(
            "\"><div class=\"scribbly-embed-frame\"><iframe src=\"https://www.youtube-nocookie.com/embed/",
        );
    }
    out.push_str(video_id);
    out.push_str("?rel=0\" title=\"");
    push_escaped(out, display_title);
    if opts.output_style == OutputStyle::Semantic {
        out.push_str(
            "\" loading=\"lazy\" allow=\"accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share\" referrerpolicy=\"strict-origin-when-cross-origin\" allowfullscreen></iframe></figure>\n",
        );
    } else {
        out.push_str(
            "\" loading=\"lazy\" allow=\"accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share\" referrerpolicy=\"strict-origin-when-cross-origin\" allowfullscreen></iframe></div></figure>\n",
        );
    }
}

/// Write a privacy-friendly (`data-dnt="true"`) X/Twitter embed `<figure>`.
pub fn push_x_embed(out: &mut String, handle: &str, tweet_id: &str, opts: &RenderOptions) {
    out.push_str("<figure");
    opts.push_class_attr(
        out,
        "embed_x",
        Some("scribbly-embed scribbly-embed-x"),
        Some("scribbly-embed scribbly-embed-x"),
    );
    out.push_str(
        " data-scribbly-x=\"true\"><blockquote class=\"twitter-tweet\" data-theme=\"light\" data-dnt=\"true\"><a href=\"https://twitter.com/",
    );
    out.push_str(handle);
    out.push_str("/status/");
    out.push_str(tweet_id);
    if opts.output_style == OutputStyle::Semantic {
        out.push_str("\" target=\"_blank\" rel=\"noopener noreferrer\">View post by @");
    } else {
        out.push_str(
            "\" target=\"_blank\" rel=\"noopener noreferrer\" class=\"scribbly-embed-link\">View post by @",
        );
    }
    out.push_str(handle);
    out.push_str(" on X</a></blockquote></figure>\n");
}

#[inline]
fn is_valid_yt_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[inline]
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len()
        && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

#[inline]
fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}
