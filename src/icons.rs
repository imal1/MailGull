use gpui::{prelude::*, *};
use std::borrow::Cow;
pub struct Icons;
impl AssetSource for Icons {
    fn load(&self, name: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let (name, filled) = match name {
            "starred" => ("star", true),
            "write" => ("write", true),
            _ => name
                .strip_prefix("filled/")
                .map_or((name, false), |s| (s, true)),
        };
        let solid = match name {
            "write" => Some("M3 17.1l11-11 4 4-11 11H3a.45.45 0 0 1-.45-.46Zm12.4-12.4 1.8-1.8a1.9 1.9 0 0 1 2.7 0l1.3 1.3a1.9 1.9 0 0 1 0 2.7l-1.8 1.8Z"),
            "inbox" => Some("M5 3h14a3 3 0 0 1 3 3v12a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V6a3 3 0 0 1 3-3ZM4.2 6v6h4.6l2.1 3h2.2l2.1-3h4.6V6a.8.8 0 0 0-.8-.8H5a.8.8 0 0 0-.8.8Z"),
            "clock" => Some("M22 12A10 10 0 1 1 2 12a10 10 0 1 1 20 0ZM11 6v6.6l4.9 3.3 1.1-1.7-4-2.7V6z"),
            "sent" => Some("M3.8 3.2 22 11.4a.7.7 0 0 1 0 1.2L3.8 20.8A1.2 1.2 0 0 1 2 19.7V13l11-1-11-1V4.3a1.2 1.2 0 0 1 1.8-1.1Z"),
            "draft" => Some("M6 2h8l6 6v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2Zm7 2v5h5ZM8 12v2h8v-2Zm0 4v2h6v-2Z"),
            "social" => Some("M13.7 8a4.2 4.2 0 1 1-8.4 0 4.2 4.2 0 0 1 8.4 0ZM1 19c0-7.6 17-7.6 17 0v1H1ZM15 4.2a4 4 0 1 1 0 7.6 6 6 0 0 0 0-7.6ZM17 13.8q6 .8 6 5.2v1h-3q0-4.4-3-6.2Z"),
            "updates" => Some("M22 12A10 10 0 1 1 2 12a10 10 0 1 1 20 0ZM11 11v6h2v-6ZM11 7v2h2V7Z"),
            "promo" => Some("M2 4a2 2 0 0 1 2-2h7.4a2 2 0 0 1 1.4.6l8.6 8.6a2 2 0 0 1 0 2.8L14 21.4a2 2 0 0 1-2.8 0l-8.6-8.6a2 2 0 0 1-.6-1.4ZM8.5 7a1.5 1.5 0 1 1-3 0 1.5 1.5 0 1 1 3 0Z"),
            "forums" => Some("M4 2.5h11a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H7L2 18V4.5a2 2 0 0 1 2-2ZM19 7h1a2 2 0 0 1 2 2v13l-5-3.5H9v-2h6a4 4 0 0 0 4-4Z"),
            "panel" => Some("M5 3h14a3 3 0 0 1 3 3v12a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V6a3 3 0 0 1 3-3ZM13 5v14h6q1 0 1-1V6q0-1-1-1Z"),
            "queue" => Some("M5 3H9v2H5q-1 0-1 1v7h4l2.3 3h3.4l2.3-3h4V6q0-1-1-1h-4V3h4q3 0 3 3v12q0 3-3 3H5q-3 0-3-3V6q0-3 3-3ZM11 13V6.2l-2 2-1.5-1.5L12 2.2l4.5 4.5L15 8.2l-2-2V13Z"),
            _ => None,
        }.filter(|_| filled);
        let path = match name {
            "logo" => {
                "M2 7 C5 6 8 7 12 10 C16 6 20 5 23 6 L12 16 Z M4 11 L12 18 L20 11 V18 Q20 20 18 20 H6 Q4 20 4 18 Z"
            }
            "menu" => "M4 6h16M4 12h16M4 18h16",
            "write" => {
                "M4 16.25V20h3.75L20.1 7.65a1.8 1.8 0 0 0 0-2.55l-1.2-1.2a1.8 1.8 0 0 0-2.55 0Z M14 6.25 17.75 10"
            }
            "inbox" => {
                "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z M3 13h5l2 3h4l2-3h5"
            }
            "mail" => {
                "M5 5h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2ZM4 7l8 5 8-5"
            }
            "read" => "M3 9l9-6 9 6v11H3zM3 9l9 6 9-6",
            "star" => {
                "M12 3.1 14.8 9l6.5.8-4.75 4.55 1.2 6.35L12 17.55 6.25 20.7l1.2-6.35L2.7 9.8 9.2 9Z"
            }
            "clock" => "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 7v5l3.6 2.3",
            "sent" => {
                "M3.7 4.3 21 12 3.7 19.7a.49.49 0 0 1-.7-.46V4.76a.49.49 0 0 1 .7-.46ZM3.4 12h9"
            }
            "draft" => {
                "M6.5 3h7L19 8.5v11a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19.5v-15A1.5 1.5 0 0 1 6.5 3ZM13 3.5V9h5.5M9 13h6m-6 4h4"
            }
            "alerts" => "M12 3a6 6 0 0 1 6 6v4l2 4H4l2-4V9a6 6 0 0 1 6-6zM10 20q2 2 4 0",
            "important" => "M3 5h11l7 7-7 7H3l6-7z",
            "tag" => {
                "M4 5h10.5a2 2 0 0 1 1.6.8l4.5 6.2-4.5 6.2a2 2 0 0 1-1.6.8H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1Z"
            }
            "archive" => {
                "M4 4h16l1 3v1H3V7l1-3zM4 8v10a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8m-8 3v5m-2.5-2.5L12 16l2.5-2.5"
            }
            "mailbox" => "M4 5h16v15H4zM2 5h20V2H2zM9 10h6",
            "spam" => "M8 3h8l5 5v8l-5 5H8l-5-5V8z M12 7v6 M12 16v.7",
            "trash" => {
                "M5 6h14M9.5 3.5h5M7 6v12.5A1.5 1.5 0 0 0 8.5 20h7a1.5 1.5 0 0 0 1.5-1.5V6M10.5 10v6m3-6v6"
            }
            "search" => "M17 10.25a6.75 6.75 0 1 1-13.5 0 6.75 6.75 0 1 1 13.5 0ZM15.1 15.1 21 21",
            "settings" => {
                "M9 4l1-2h4l1 2 2.3 1.3 2.3-.2 2 3.5-1.4 1.7v3.4l1.4 1.7-2 3.5-2.3-.2L15 20l-1 2h-4l-1-2-2.3-1.3-2.3.2-2-3.5 1.4-1.7v-3.4L2.4 8.6l2-3.5 2.3.2z M15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0"
            }
            "tune" => "M3 6h3m4 0h11M3 12h11m4 0h3M3 18h5m4 0h9M8 4v4m8 2v4m-6 2v4",
            "sync" => "M19 9A7.6 7.6 0 1 0 19 15M19.5 4.2V9H15",
            "select" => "M7 8l5-5 5 5M7 16l5 5 5-5",
            "triangle-down" => "M3 4h18l-9 16z",
            "triangle-right" => "M4 3l16 9-16 9z",
            "chev" => "M6.6 9.4 12 14.8l5.4-5.4",
            "up" => "M6.6 14.6 12 9.2l5.4 5.4",
            "left" => "M14.6 6.6 9.2 12l5.4 5.4",
            "right" => "M9.4 6.6 14.8 12l-5.4 5.4",
            "back" => "M20 12H4m7-7l-7 7 7 7",
            "close" => "M6 6l12 12M6 18L18 6",
            "plus" => "M5 12h14M12 5v14",
            "check" => "M4.3 12.4 9.4 17.5 20 6.8",
            "box" => "M4 4h16v16H4z",
            "checked" => "M4 4h16v16H4z M7 12l4 4 6-7",
            "more" => "M12 5.5v.04M12 12v.04M12 18.5v.04",
            "social" => {
                "M12.75 8.25a3.25 3.25 0 1 1-6.5 0 3.25 3.25 0 1 1 6.5 0ZM2.5 18q0-4.2 7-4.2t7 4.2v1h-14ZM16 5.1a3.25 3.25 0 0 1 0 6.3m2 2.9c2.1.6 3.5 1.7 3.5 3.7v1H20"
            }
            "promo" => {
                "M3 5a2 2 0 0 1 2-2h6.1a2 2 0 0 1 1.4.6l8 8a1.8 1.8 0 0 1 0 2.6l-6.3 6.3a1.8 1.8 0 0 1-2.6 0l-8-8a2 2 0 0 1-.6-1.4ZM8 7.5a.5.5 0 1 1-1 0 .5.5 0 0 1 1 0Z"
            }
            "updates" => "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 11.4V16m0-8.2V8",
            "forums" => {
                "M4.5 3.5h10A1.5 1.5 0 0 1 16 5v7a1.5 1.5 0 0 1-1.5 1.5H7l-4 3.3V5a1.5 1.5 0 0 1 1.5-1.5ZM20.5 8v12.5L17 17.7H9.5"
            }
            "spark" => {
                "M10 3.5C11.4 9.3 12.7 10.6 18.5 12 12.7 13.4 11.4 14.7 10 20.5 8.6 14.7 7.3 13.4 1.5 12 7.3 10.6 8.6 9.3 10 3.5ZM19.3 2.2v5.4m-2.7-2.7H22"
            }
            "paperclip" => "M15 7l-8 8a2.1 2.1 0 1 0 3 3L20 8a4 4 0 1 0-6-6L4 12a6 6 0 1 0 8 8l8-8",
            "download" => "M12 3v12 M7 10l5 5 5-5 M4 16v4h16v-4",
            "reply" => "M10 5L3 12l7 7v-4c5 0 8 1 11 4-1-8-4-10-11-10z",
            "replyall" => "M8 5L2 12l6 7 M14 5l-6 7 6 7v-4q5 0 8 4-1-9-8-10z",
            "forward" => "M14 5l7 7-7 7v-4c-5 0-8 1-11 4 1-8 4-10 11-10z",
            "panel" => {
                "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2ZM11 4v16"
            }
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
            "queue" => {
                "M8 4H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2h-3M12 12V3m-3 3 3-3 3 3M3.5 14H8l2 2.5h4l2-2.5h4.5"
            }
            "help" => {
                "M21.3 12a9.3 9.3 0 1 1-18.6 0 9.3 9.3 0 1 1 18.6 0M9.5 9a2.6 2.6 0 1 1 4.2 2.1Q12 12 12 13.6M12 16.8v.2"
            }
            "layers" => "M12 3 2 8l10 5 10-5-10-5M2 12l10 5 10-5M2 16l10 5 10-5",
            "book" => "M12 6q-5-3-10-1v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14",
            "film" => "M3 4h18v16H3zM7 4v16m10-16v16M3 9h4m10 0h4M3 15h4m10 0h4M7 12h10",
            "drop" => "M12 2Q5 11 5 15a7 7 0 1 0 14 0q0-4-7-13",
            "code" => "M7 7l-5 5 5 5m10 0 5-5-5-5m-3-3-4 16",
            "plane" => "M2 13l8-3V5c0-4 4-4 4 0v5l8 3v2l-8-1v4l3 2v1l-5-1-5 1v-1l3-2v-4l-8 1z",
            "brief" => {
                "M5 7h14q2 0 2 2v9q0 2-2 2H5q-2 0-2-2V9q0-2 2-2M9 7V4h6v3M3 11q9 5 18 0M12 12v3"
            }
            "home" => "M2 11 12 3l10 8M5 10v10h14V10M10 20v-7h4v7",
            "ticket" => "M2 5h20v5a2 2 0 0 0 0 4v5H2v-5a2 2 0 0 0 0-4zM15 5v3m0 3v2m0 3v3",
            "minus" => "M5 12h14",
            "expand" => "M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5",
            "switch" => "M5 8h14l-4-4m4 12H5l4 4",
            _ => return Ok(None),
        };
        let path = solid.unwrap_or(path);
        let fill = if filled || name == "logo" {
            "black"
        } else {
            "none"
        };
        let stroke = match name {
            "logo" => 0.,
            _ if solid.is_some() => 0.,
            "more" => 3.8,
            "check" => 2.6,
            "star" => 1.9,
            "tag" if filled => 1.3,
            "spark" if filled => 1.55,
            _ => 2.,
        };
        Ok(Some(Cow::Owned(format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' width='24' height='24'><path d='{path}' fill='{fill}' fill-rule='evenodd' stroke='black' stroke-width='{stroke}' stroke-linecap='round' stroke-linejoin='round'/></svg>").into_bytes())))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}
pub fn filled_icon(name: &'static str, size: f32, color: u32) -> Svg {
    match name {
        "inbox" | "clock" | "sent" | "draft" | "social" | "updates" | "promo" | "forums"
        | "panel" | "queue" | "star" | "tag" | "folder" | "spark" => {
            icon(name, size, color).path(format!("filled/{name}"))
        }
        _ => icon(name, size, color),
    }
}
pub fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(name)
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}
