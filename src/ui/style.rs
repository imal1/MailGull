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
    pub compose: u32,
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
                base: 0x171a20,
                sheet: 0x21252c,
                subtle: 0x1d2128,
                ink: 0xe6eaf2,
                muted: 0xaeb9c9,
                faint: 0x97a4b7,
                border: 0x343c46,
                chip: 0x293441,
                blue: 0x93bcff,
                selected: 0x234372,
                compose: 0x254773,
                hover: 0x303844,
                bad: 0xffaca1,
                positive: 0x7bd5b4,
                warm: 0xffc34a,
                accent: 0xb9a6ff,
                field: 0x2a323f,
            }
        } else {
            Self {
                base: 0xf5f8fd,
                sheet: 0xffffff,
                subtle: 0xf2f6fc,
                ink: 0x1e2939,
                muted: 0x536174,
                faint: 0x78859a,
                border: 0xe2e8f1,
                chip: 0xeaf1fb,
                blue: 0x155fc7,
                selected: 0xd7e7ff,
                compose: 0xc4e7ff,
                hover: 0xe7eef8,
                bad: 0xba332b,
                positive: 0x187456,
                warm: 0xf7ad16,
                accent: 0x6750bd,
                field: 0xeaf1fb,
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
    div().mx(px(6.)).w(px(1.)).h(px(19.)).bg(rgb(p.border))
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
    div()
        .id(id)
        .cursor_pointer()
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.perform(action.clone(), window, cx);
        }))
}
struct Hint(String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        text(self.0.clone(), 12., 0xffffff)
            .bg(rgb(0x343942))
            .px(px(9.))
            .py(px(5.))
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
        Act::ToggleSplit => "切换阅读窗格",
        Act::SaveDraft => "保存草稿并关闭",
        Act::Discard => "舍弃草稿",
        Act::Minimize => "最小化撰写窗口",
        Act::Restore => "展开撰写窗口",
        Act::PreviewDraft => "预览邮件",
        Act::Attach => "添加附件",
        Act::Detach(_) => "移除附件",
        Act::PreviewFile(_) => "预览附件",
        Act::File(_, _, true) => "下载附件",
        Act::Done(_) => "更改完成状态",
        Act::AmpSlide(true) => "下一张",
        Act::AmpSlide(false) => "上一张",
        Act::HideAi => "关闭智能助手",
        _ => "关闭 · Esc",
    };
    click(id, action, cx)
        .tooltip(tooltip(label))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(34.))
        .rounded_full()
        .hover(move |e| e.bg(rgb(p.hover)))
        .child(icon(glyph, 18., p.muted))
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
        .gap(px(6.))
        .px(px(13.))
        .h(px(33.))
        .rounded(px(17.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p.blue))
        .hover(move |e| e.bg(rgb(p.hover)))
        .child(label)
}
pub(super) fn primary(
    label: &'static str,
    action: Act,
    cx: &mut Context<Mailbox>,
) -> Stateful<Div> {
    click(label, action, cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .px(px(19.))
        .h(px(36.))
        .rounded(px(18.))
        .bg(rgb(0x115ec8))
        .hover(|s| s.bg(rgb(0x0a50ab)))
        .text_color(rgb(0xffffff))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
}
pub(super) fn badge(label: impl Into<SharedString>, fg: u32, bg: u32) -> Div {
    text(label, 11., fg)
        .px(px(7.))
        .py(px(2.))
        .rounded(px(6.))
        .bg(rgb(bg))
        .flex_none()
        .whitespace_nowrap()
}
pub(super) fn avatar(name: &str, diameter: f32) -> Div {
    let colors = [
        0x1965bd, 0x1c866b, 0x8854b6, 0xb35d45, 0x357b90, 0xb44e77, 0x645bbd,
    ];
    let label = display_name(name);
    let ch = label.chars().next().unwrap_or('M');
    row()
        .size(px(diameter))
        .flex_none()
        .rounded_full()
        .justify_center()
        .bg(rgb(colors[ch as usize % colors.len()]))
        .child(medium(
            ch.to_uppercase().to_string(),
            diameter * 0.42,
            0xffffff,
        ))
}
pub(super) fn time_label(ts: i64, full: bool) -> String {
    let Some(date) =
        chrono::DateTime::from_timestamp(ts, 0).map(|v| v.with_timezone(&chrono::Local))
    else {
        return String::new();
    };
    let now = chrono::Local::now();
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
    0xf7ad16, 0xf78515, 0xd34838, 0x9652b6, 0x368be6, 0x209768, 0xcf3924, 0xf47d20, 0xf2a612,
    0x198958, 0x3674ce, 0x894ec2,
];
pub(super) fn star_symbol(style: u8, color: u32) -> AnyElement {
    if style < 6 {
        icon("starred", 17., color).into_any_element()
    } else {
        medium(
            ["!", "»", "!", "✓", "i", "?"]
                .get(style as usize - 6)
                .copied()
                .unwrap_or("★"),
            13.,
            0xffffff,
        )
        .flex()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded(px(4.))
        .bg(rgb(color))
        .into_any_element()
    }
}
