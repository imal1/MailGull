use super::*;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub base: u32,
    pub sheet: u32,
    pub subtle: u32,
    pub ink: u32,
    pub muted: u32,
    pub faint: u32,
    pub border: u32,
    pub chip: u32,
    pub blue: u32,
    pub selected: u32,
    pub on_primary: u32,
    pub on_selected: u32,
    pub on_chip: u32,
    pub icons: u32,
    pub outline: u32,
    pub focus: u32,
    pub chosen: u32,
    pub on_bad: u32,
    pub hover: u32,
    pub bad: u32,
    pub positive: u32,
    pub warm: u32,
    pub accent: u32,
    pub field: u32,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                base: 0x242932,
                sheet: 0x1c2027,
                subtle: 0x242932,
                ink: 0xf3f5fb,
                muted: 0xbdc6d5,
                faint: 0xabb7c7,
                border: 0x353f4e,
                chip: 0x29313e,
                blue: 0x67b5ff,
                selected: 0x244673,
                on_primary: 0x06192e,
                on_selected: 0xf3f5fb,
                on_chip: 0xdce8f8,
                icons: 0xbdc6d5,
                outline: 0x8c98ab,
                focus: 0x67b5ff,
                chosen: 0x243b5c,
                on_bad: 0x3b0b0d,
                hover: 0x29313e,
                bad: 0xff9692,
                positive: 0x66dcab,
                warm: 0xf0a84b,
                accent: 0x67b5ff,
                field: 0x242a35,
            }
        } else {
            Self {
                base: 0xdcecff,
                sheet: 0xffffff,
                subtle: 0xf2f7fd,
                ink: 0x212a3b,
                muted: 0x576479,
                faint: 0x637188,
                border: 0xdfe6ef,
                chip: 0xe0ebfa,
                blue: 0x1558c8,
                selected: 0xc6deff,
                on_primary: 0xffffff,
                on_selected: 0x073660,
                on_chip: 0x1b4069,
                icons: 0x405168,
                outline: 0x697b91,
                focus: 0x0859cf,
                chosen: 0xd4e6ff,
                on_bad: 0xffffff,
                hover: 0xe4effe,
                bad: 0xb12a36,
                positive: 0x11935f,
                warm: 0xffb521,
                accent: 0x1558c8,
                field: 0xeaf3ff,
            }
        }
    }
}
pub(super) fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col()
}
pub(super) fn spacer() -> Div {
    div().flex_1().min_w_0()
}
pub(super) fn divider(p: Palette) -> Div {
    div().w_full().h(px(1.)).flex_none().bg(rgb(p.border))
}
pub(super) fn sep(p: Palette) -> Div {
    div()
        .mx(px(4.))
        .w(px(1.))
        .h(px(14.))
        .flex_none()
        .bg(rgb(p.border))
}
pub(super) fn text(label: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .text_color(rgb(color))
        .child(label.into())
}
pub(super) fn medium(label: impl Into<SharedString>, size: f32, color: u32) -> Div {
    text(label, size, color).font_weight(FontWeight::SEMIBOLD)
}
pub(super) fn click(
    id: impl Into<ElementId>,
    action: Act,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    // Menus follow the trigger's frame, even if the click was on its edge.
    let trigger = matches!(
        &action,
        Act::Toggle(Popup::Accounts | Popup::More | Popup::Selection | Popup::Writing)
            | Act::Server(
                account::Action::Choose
                    | account::Action::SelectProtocol
                    | account::Action::SelectTls(_)
            )
    )
    .then(|| std::rc::Rc::new(std::cell::Cell::new(None)));
    div()
        .id(id)
        .cursor_pointer()
        .when_some(trigger.clone(), |d, frame| {
            d.relative().child(
                canvas(move |bounds, _, _| frame.set(Some(bounds)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
        })
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.perform(action.clone(), window, cx);
            if let Some(bounds) = trigger.as_ref().and_then(|frame| frame.get()) {
                this.menu_anchor = bounds;
            }
        }))
}
struct Hint(String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        text(self.0.clone(), 11.5, 0xffffff)
            .bg(rgb(0x343942))
            .px(px(7.))
            .py(px(3.5))
            .rounded(px(5.))
            .shadow_sm()
    }
}

pub(super) fn tooltip(
    label: impl Into<String>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label = label.into();
    move |_, cx| cx.new(|_| Hint(label.clone())).into()
}

pub(super) fn tool(
    id: impl Into<ElementId>,
    glyph: &'static str,
    action: Act,
    p: Palette,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    let diameter = match &action {
        Act::Toggle(Popup::Help) | Act::Collapse | Act::Screen(Screen::Settings)
            if matches!(glyph, "help" | "settings" | "menu") =>
        {
            16.
        }
        Act::Search | Act::Toggle(Popup::Advanced) if matches!(glyph, "search" | "tune") => 15.,
        Act::Page(_) => 15.,
        _ => 15.5,
    };
    let label = match &action {
        Act::Back => "返回邮件列表 · Esc",
        Act::Clear => "清空搜索条件",
        Act::Search => "搜索邮件 · ⌘F",
        Act::Collapse => "展开或收起导航栏",
        Act::Toggle(Popup::Advanced) => "高级搜索",
        Act::Toggle(Popup::Help) => "帮助和快捷键",
        Act::Toggle(Popup::LabelEdit) => "新建标签",
        Act::EditLabel(_) => "编辑标签",
        Act::Toggle(Popup::ApplyLabel) => "添加或移除标签",
        Act::Toggle(Popup::Snooze) => "稍后提醒",
        Act::Toggle(Popup::More) => "更多操作",
        Act::Screen(Screen::Settings) => "设置",
        Act::ToggleAll => "选择或取消选择本页",
        Act::Mark(key) => match key.as_str() {
            "inbox" => "移回收件箱",
            "archive" => "归档 · E",
            "spam" => "移入垃圾邮件",
            "trash" => "移到回收站",
            "unread" => "标为未读",
            _ => "标为已读",
        },
        Act::Page(true) => "下一页或下一封",
        Act::Page(false) => "上一页或上一封",
        Act::Refresh => "刷新邮件",
        Act::Ask(Assist::Inbox) => "重新整理",
        Act::ToggleSplit => "切换阅读窗格",
        Act::SaveDraft => "保存草稿并关闭",
        Act::Discard | Act::ConfirmDiscard(_) => "丢弃草稿",
        Act::Preference(Preference::Model) => "本机模型设置",
        Act::Minimize => "最小化撰写窗口",
        Act::ResizeDraft => "切换撰写窗口大小",
        Act::Restore => "展开撰写窗口",
        Act::PreviewDraft => "预览邮件",
        Act::Attach => "添加附件",
        Act::Import => "导入本地邮件",
        Act::Detach(_) => "移除附件",
        Act::PreviewFile(_) => "预览附件",
        Act::File(_, _, true) => "下载附件",
        Act::Done(_) => "更改完成状态",
        Act::AmpSlide(true) => "下一张",
        Act::AmpSlide(false) => "上一张",
        Act::HideAi => "关闭智能助手",
        _ => "关闭 · Esc",
    };
    let danger = matches!(&action, Act::Discard | Act::ConfirmDiscard(_))
        || matches!(&action, Act::Mark(k) if k == "trash");
    let color = if matches!(action, Act::Discard | Act::ConfirmDiscard(_)) {
        p.bad
    } else {
        p.icons
    };
    click(id, action, cx)
        .aria_label(label)
        .tooltip(tooltip(label))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_full()
        .hover(move |e| {
            e.bg(if danger {
                tint(p.bad, 0.10)
            } else {
                tint(p.blue, 0.08)
            })
        })
        .active(move |e| e.bg(tint(if danger { p.bad } else { p.blue }, 0.14)))
        .child(icon(glyph, diameter, color))
}
pub(super) fn button(
    label: &'static str,
    action: Act,
    p: Palette,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    click(label, action, cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .px(px(10.))
        .h(px(28.))
        .rounded_full()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p.blue))
        .hover(move |e| e.bg(rgb(p.hover)))
        .active(move |e| e.bg(rgb(p.selected)))
        .child(label)
}
pub(super) fn primary(
    label: &'static str,
    action: Act,
    p: Palette,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    let danger = matches!(
        action,
        Act::DeleteLabel | Act::RemoveRule(_) | Act::Disconnect | Act::Discard
    );
    let (bg, fg) = if danger {
        (p.bad, p.on_bad)
    } else {
        (p.blue, p.on_primary)
    };
    click(label, action, cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(30.))
        .rounded_full()
        .text_size(px(12.5))
        .px(px(14.))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .font_weight(FontWeight::SEMIBOLD)
        .hover(move |d| d.bg(rgb(mix(bg, fg, 0.07))).shadow_sm())
        .active(move |d| d.bg(rgb(mix(bg, fg, 0.14))))
        .child(label)
}

pub(super) fn tint(color: u32, alpha: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(alpha)
}
pub(super) fn mix(bg: u32, fg: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let base = ((bg >> shift) & 255) as f32;
        let color = ((fg >> shift) & 255) as f32;
        (base + (color - base) * amount).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}
pub(super) fn gradient(start: u32, end: u32) -> Background {
    linear_gradient(
        145.,
        linear_color_stop(rgb(start), 0.),
        linear_color_stop(rgb(end), 1.),
    )
}
pub(super) fn check_box(checked: bool, mixed: bool, p: Palette) -> Div {
    row()
        .size(px(15.))
        .flex_none()
        .rounded(px(3.5))
        .justify_center()
        .when(!checked && !mixed, |d| {
            d.border_1().border_color(rgb(p.outline))
        })
        .when(checked || mixed, |d| d.bg(rgb(p.blue)))
        .when(checked && !mixed, |d| {
            d.child(icon("check", 12.5, p.on_primary))
        })
        .when(mixed, |d| {
            d.child(
                div()
                    .w(px(8.))
                    .h(px(1.8))
                    .rounded_full()
                    .bg(rgb(p.on_primary)),
            )
        })
}
pub(super) fn label_tag(name: &str, color: u32, p: Palette) -> Div {
    let dark = p.sheet != 0xffffff;
    let fg = if dark {
        mix(color, 0xffffff, 0.45)
    } else {
        mix(color, p.ink, 0.43)
    };
    text(name.to_owned(), 11., fg)
        .font_weight(FontWeight::MEDIUM)
        .px(px(6.))
        .line_height(px(17.))
        .rounded(px(5.))
        .flex_none()
        .max_w(px(96.))
        .truncate()
        .bg(tint(color, if dark { 0.23 } else { 0.13 }))
}
pub(super) fn badge(label: impl Into<SharedString>, fg: u32, bg: u32) -> Div {
    text(label, 11., fg)
        .px(px(6.))
        .py(px(1.5))
        .rounded(px(6.))
        .bg(rgb(bg))
        .flex_none()
        .whitespace_nowrap()
}
// These symbols are decorative only. They never determine mail categories.
pub(super) fn sender_glyph(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    [
        ("plane", &["航空", "出行", "airline"][..]),
        ("layers", &["精选", "newsletter"]),
        ("book", &["书店", "图书", "bookstore"]),
        ("brief", &["财务", "运营", "finance"]),
        ("film", &["影展", "影院", "cinema"]),
        ("home", &["酒店", "hotel"]),
        ("social", &["小组", "research"]),
        ("drop", &["水务"]),
        ("code", &["开发", "developer"]),
        ("ticket", &["剧场", "票务", "theatre"]),
        ("draft", &["文档", "docs"]),
        ("forums", &["社区", "forum"]),
    ]
    .into_iter()
    .find(|(_, words)| words.iter().any(|word| name.contains(word)))
    .map(|(glyph, _)| glyph)
}

fn avatar_color(name: &str, offset: Option<usize>) -> u32 {
    const COLORS: [u32; 12] = [
        0x3582e6, 0x8262cf, 0x14a1da, 0x1aa592, 0x303953, 0xdb8142, 0x6887b8, 0x2aa27a, 0xc06192,
        0xce7977, 0x4476b4, 0x6c76c9,
    ];
    let index = offset.unwrap_or_else(|| {
        name.chars().fold(0usize, |sum, c| {
            sum.wrapping_mul(31).wrapping_add(c as usize)
        })
    });
    COLORS[index % COLORS.len()]
}

impl Mailbox {
    pub(super) fn sender_color(&self, name: &str) -> u32 {
        avatar_color(name, self.sender_hues.get(name).copied())
    }
    pub(super) fn sender_avatar(&self, sender: &str, diameter: f32) -> Div {
        let name = display_name(sender);
        avatar_view(name, diameter, self.sender_color(name), sender_glyph(name))
    }
}
pub(super) fn avatar(name: &str, diameter: f32) -> Div {
    let name = display_name(name);
    avatar_view(name, diameter, avatar_color(name, None), None)
}
fn avatar_view(name: &str, diameter: f32, tone: u32, glyph: Option<&'static str>) -> Div {
    let ch = name.chars().next().unwrap_or('M');
    row()
        .size(px(diameter))
        .flex_none()
        .rounded_full()
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), rgba(0xffffff5c).into())
                .blur_radius(px(2.))
                .inset(),
        ])
        .justify_center()
        .bg(gradient(mix(tone, 0xffffff, 0.30), tone))
        .child(if let Some(glyph) = glyph {
            icon(glyph, (diameter * 0.54).round(), 0xffffff).into_any_element()
        } else {
            text(
                ch.to_uppercase().to_string(),
                if diameter >= 30. {
                    13.5
                } else if diameter >= 24. {
                    12.
                } else {
                    11.
                },
                0xffffff,
            )
            .font_weight(FontWeight::MEDIUM)
            .into_any_element()
        })
}
pub(super) fn time_label(ts: i64, full: bool) -> String {
    let Some(date) =
        chrono::DateTime::from_timestamp(ts, 0).map(|v| v.with_timezone(&chrono::Local))
    else {
        return String::new();
    };
    let now = chrono::Local::now();
    if !full && now.date_naive().pred_opt() == Some(date.date_naive()) {
        return "昨天".into();
    }
    date.format(if full {
        "%Y年%-m月%-d日 %H:%M"
    } else if date.date_naive() == now.date_naive() {
        "%H:%M"
    } else if date.format("%Y").to_string() == now.format("%Y").to_string() {
        "%-m月%-d日"
    } else {
        "%Y/%-m/%-d"
    })
    .to_string()
}
pub(super) fn highlight(value: &str, terms: &[String], p: Palette) -> StyledText {
    let mut hits = vec![];
    let hay = value.to_ascii_lowercase();
    for term in terms.iter().filter(|t| !t.is_empty()).take(32) {
        for (i, text) in hay.match_indices(&term.to_ascii_lowercase()).take(32) {
            let r = i..i + text.len();
            if !hits
                .iter()
                .any(|(old, _): &(std::ops::Range<usize>, HighlightStyle)| {
                    old.start < r.end && old.end > r.start
                })
            {
                hits.push((
                    r,
                    HighlightStyle {
                        background_color: Some(
                            rgb(if p.sheet == 0xffffff {
                                0xffe598
                            } else {
                                0x765923
                            })
                            .into(),
                        ),
                        ..Default::default()
                    },
                ));
            }
        }
    }
    hits.sort_by_key(|(r, _)| r.start);
    StyledText::new(value.to_owned()).with_highlights(hits)
}

pub(super) const STAR_COLORS: [u32; 12] = [
    0xffb521, 0xff8935, 0xef525a, 0xa669ea, 0x4d90ed, 0x30ac75, 0xda475a, 0xec8e25, 0x407ede,
    0x28a267, 0x9855cd, 0xdc7832,
];
pub(super) fn star_symbol(style: u8, color: u32) -> AnyElement {
    if style < 6 {
        icon("starred", 16., color).into_any_element()
    } else {
        medium(
            ["!", "»", "!", "✓", "i", "?"]
                .get(style as usize - 6)
                .copied()
                .unwrap_or("★"),
            11.,
            0xffffff,
        )
        .flex()
        .items_center()
        .justify_center()
        .size(px(14.))
        .rounded(px(3.5))
        .bg(rgb(color))
        .into_any_element()
    }
}
