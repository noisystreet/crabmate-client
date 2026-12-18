//! 将正文中的裸 `http://` / `https://` 收成链接（代码块、已有链接内不处理）。
//! pulldown-cmark 0.13 的 CommonMark 自动链接只认 `<https://…>`，GFM 裸 URL 需自行扫描。
//!
//! **地址边界判定不在这里**（#737 ①）：`next_http_url` / `http_url_end_at` 出自
//! `crabmate_client_api::autolink`，与 TUI 的 md 行内字符流同一份规则；本模块只做
//! pulldown 的**事件层**改写（把一段 `Text` 切成 文本 / 自动链接事件）。

use pulldown_cmark::{CowStr, Event, LinkType, Tag, TagEnd};

pub(super) use crabmate_client_api::autolink::{http_url_end_at, next_http_url, scheme_len_at};

/// 改写解析事件：段落内裸 URL → Autolink；`SoftBreak` → `HardBreak`。
pub fn rewrite_events<'a, I>(events: I) -> Vec<Event<'a>>
where
    I: Iterator<Item = Event<'a>>,
{
    let mut out = Vec::new();
    let mut skip = 0u32;
    let mut drop_empty_image = false;
    for ev in events {
        apply_event(&mut out, &mut skip, &mut drop_empty_image, ev);
    }
    out
}

fn apply_event<'a>(
    out: &mut Vec<Event<'a>>,
    skip: &mut u32,
    drop_empty_image: &mut bool,
    ev: Event<'a>,
) {
    match ev {
        Event::Start(tag) => push_start(out, skip, drop_empty_image, tag),
        Event::End(end) => push_end(out, skip, drop_empty_image, end),
        Event::SoftBreak => out.push(Event::HardBreak),
        Event::Text(text) if *skip == 0 => {
            if next_http_url(text.as_ref(), 0).is_none() {
                out.push(Event::Text(text));
            } else {
                push_autolinked_text(out, text.as_ref());
            }
        }
        other => out.push(other),
    }
}

fn push_start<'a>(
    out: &mut Vec<Event<'a>>,
    skip: &mut u32,
    drop_empty_image: &mut bool,
    tag: Tag<'a>,
) {
    let Some(tag) = rewrite_image_dest(tag) else {
        *drop_empty_image = true;
        *skip = skip.saturating_add(1);
        return;
    };
    if skip_start(&tag) {
        *skip = skip.saturating_add(1);
    }
    out.push(Event::Start(tag));
}

fn push_end<'a>(
    out: &mut Vec<Event<'a>>,
    skip: &mut u32,
    drop_empty_image: &mut bool,
    end: TagEnd,
) {
    if skip_end(&end) {
        *skip = skip.saturating_sub(1);
    }
    if *drop_empty_image && end == TagEnd::Image {
        *drop_empty_image = false;
        return;
    }
    out.push(Event::End(end));
}

fn rewrite_image_dest(tag: Tag<'_>) -> Option<Tag<'_>> {
    match tag {
        Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        } => {
            let dest = super::workspace_image::rewrite_chat_image_dest(dest_url.as_ref());
            if dest.is_empty() {
                return None;
            }
            Some(Tag::Image {
                link_type,
                dest_url: CowStr::from(dest),
                title,
                id,
            })
        }
        other => Some(other),
    }
}

fn skip_start(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::CodeBlock(_) | Tag::Link { .. } | Tag::Image { .. }
    )
}

fn skip_end(end: &TagEnd) -> bool {
    matches!(end, TagEnd::CodeBlock | TagEnd::Link | TagEnd::Image)
}

fn push_autolinked_text<'a>(out: &mut Vec<Event<'a>>, text: &str) {
    let mut i = 0usize;
    while let Some((start, end)) = next_http_url(text, i) {
        if start > i {
            out.push(Event::Text(CowStr::from(text[i..start].to_string())));
        }
        push_autolink_events(out, &text[start..end]);
        i = end;
    }
    if i < text.len() {
        out.push(Event::Text(CowStr::from(text[i..].to_string())));
    }
}

fn push_autolink_events<'a>(out: &mut Vec<Event<'a>>, url: &str) {
    let owned = url.to_string();
    out.push(Event::Start(Tag::Link {
        link_type: LinkType::Autolink,
        dest_url: CowStr::from(owned.clone()),
        title: CowStr::from(""),
        id: CowStr::from(""),
    }));
    out.push(Event::Text(CowStr::from(owned)));
    out.push(Event::End(TagEnd::Link));
}
