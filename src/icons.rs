use gpui::{prelude::*, *};
use std::borrow::Cow;
pub struct Icons;
impl AssetSource for Icons {
    fn load(&self, name: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let path = match name {
            "logo" => {
                "M2 7 C5 6 8 7 12 10 C16 6 20 5 23 6 L12 16 Z M4 11 L12 18 L20 11 V18 Q20 20 18 20 H6 Q4 20 4 18 Z"
            }
            "menu" => "M4 6h16M4 12h16M4 18h16",
            "write" => "M4 16v4h4L21 7l-4-4L4 16z M14 6l4 4",
            "inbox" => "M3 12l3-8h12l3 8v7H3zM3 12h5l2 3h4l2-3h5",
            "mail" => "M3 5h18v14H3z M3 6l9 7 9-7",
            "read" => "M3 9l9-6 9 6v11H3zM3 9l9 6 9-6",
            "star" | "starred" => {
                "M12 2.6l2.8 6.1 6.8.9-5 4.7 1.3 6.7-5.9-3.3L6 21l1.3-6.7-5-4.7 6.8-.9z"
            }
            "clock" => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M12 7v5l3.5 2",
            "sent" => "M3 3L22 12 3 21 6 12zM6 12h16",
            "draft" => "M5 3h9l5 5v13H5z M14 3v6h5M8 13h8M8 17h6",
            "alerts" => "M12 3a6 6 0 0 1 6 6v4l2 4H4l2-4V9a6 6 0 0 1 6-6zM10 20q2 2 4 0",
            "important" => "M3 5h11l7 7-7 7H3l6-7z",
            "tag" => "M3 4h11l7 8-7 8H3z",
            "archive" => "M3 4h18v4H3z M5 8v12h14V8M12 10v7M9 14l3 3 3-3",
            "mailbox" => "M4 5h16v15H4zM2 5h20V2H2zM9 10h6",
            "spam" => "M8 3h8l5 5v8l-5 5H8l-5-5V8z M12 7v6 M12 16v.7",
            "trash" => "M4 6h16 M9 6V3h6v3 M6 6l1 15h10l1-15M10 10v7 M14 10v7",
            "search" => "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0 M15.5 15.5l5 5",
            "settings" => {
                "M9 4l1-2h4l1 2 2.3 1.3 2.3-.2 2 3.5-1.4 1.7v3.4l1.4 1.7-2 3.5-2.3-.2L15 20l-1 2h-4l-1-2-2.3-1.3-2.3.2-2-3.5 1.4-1.7v-3.4L2.4 8.6l2-3.5 2.3.2z M15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0"
            }
            "tune" => {
                "M3 6h3 M10 6h11 M3 12h10 M17 12h4M3 18h3M10 18h11 M10 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0 M17 12a2 2 0 1 1-4 0 2 2 0 1 1 4 0M10 18a2 2 0 1 1-4 0 2 2 0 1 1 4 0"
            }
            "sync" => "M20 10a8 8 0 1 0-1 7 M20 4v6h-6",
            "chev" => "M6 9l6 6 6-6",
            "up" => "M6 15l6-6 6 6",
            "left" => "M15 6l-6 6 6 6",
            "right" => "M9 6l6 6-6 6",
            "back" => "M20 12H4m7-7l-7 7 7 7",
            "close" => "M6 6l12 12M6 18L18 6",
            "plus" => "M5 12h14M12 5v14",
            "check" => "M4 12l5 5L20 6",
            "box" => "M4 4h16v16H4z",
            "checked" => "M4 4h16v16H4z M7 12l4 4 6-7",
            "more" => "M12 5v.6 M12 12v.6 M12 19v.6",
            "social" => {
                "M13 8a3 3 0 1 1-6 0 3 3 0 1 1 6 0M3 19v-1c0-5 14-5 14 0v1z M16 5q5 3 0 6 M18 14q4 1 3 5h-1"
            }
            "promo" => "M3 3h9l9 9-9 9-9-9z M9 8a1 1 0 1 1-2 0 1 1 0 1 1 2 0",
            "updates" => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M12 11v5m0-9v.5",
            "forums" => "M3 3h14v12H8l-5 4zM20 7h1v14l-4-3h-6",
            "spark" => {
                "M10 3c1 6 2 8 8 9-6 1-7 3-8 9-1-6-2-8-8-9 6-1 7-3 8-9zM19 2v6M16 5h6M19 17v5M16.5 19.5h5"
            }
            "paperclip" => "M15 7l-8 8a2.1 2.1 0 1 0 3 3L20 8a4 4 0 1 0-6-6L4 12a6 6 0 1 0 8 8l8-8",
            "download" => "M12 3v12 M7 10l5 5 5-5 M4 16v4h16v-4",
            "reply" => "M10 5L3 12l7 7v-4c5 0 8 1 11 4-1-8-4-10-11-10z",
            "replyall" => "M8 5L2 12l6 7 M14 5l-6 7 6 7v-4q5 0 8 4-1-9-8-10z",
            "forward" => "M14 5l7 7-7 7v-4c-5 0-8 1-11 4 1-8 4-10 11-10z",
            "panel" => "M3 4h18v16H3zM11 4v16",
            "mute" => "M4 4l16 16 M8 5a6 6 0 0 1 10 4v4 M6 8v5l-2 4h12 M10 20q2 2 4 0",
            "globe" => {
                "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M3 12h18 M12 3c-5 5-5 13 0 18 M12 3c5 5 5 13 0 18"
            }
            "folder" => "M3 5h7l2 2h9v13H3zM3 10h18",
            "eye" => "M2 12q10-14 20 0-10 14-20 0zM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0",
            "account" => {
                "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M15 9a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M6 19c0-6 12-6 12 0"
            }
            "local" => "M4 4h16v13H4z M8 21h8M12 17v4",
            _ => return Ok(None),
        };
        let fill = if matches!(name, "starred" | "logo") {
            "black"
        } else {
            "none"
        };
        let stroke = if name == "more" {
            3.5
        } else if name == "logo" {
            0.4
        } else {
            1.8
        };
        Ok(Some(Cow::Owned(format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' width='24' height='24'><path d='{path}' fill='{fill}' stroke='black' stroke-width='{stroke}' stroke-linecap='round' stroke-linejoin='round'/></svg>").into_bytes())))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}
pub fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(name)
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}
