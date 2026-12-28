//! TestAppContext owns the clipboard. Never replace the desktop pasteboard.
use super::*;

#[::core::prelude::v1::test]
fn secret_fields_never_copy_or_expose_marked_text() {
    let mut context = TestAppContext::single();
    let view = context.add_window(|_, cx| Editor::new("entry", false, false, cx));
    view.update(&mut context, |editor, window, cx| {
        let key = |e: &mut Editor, k: &'static str, w: &mut Window, cx: &mut Context<Editor>| {
            e.key(
                &KeyDownEvent {
                    keystroke: Keystroke::parse(k).unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                w,
                cx,
            )
        };
        editor.set("first", cx);
        key(editor, "cmd-a", window, cx);
        key(editor, "cmd-x", window, cx);
        assert!(editor.value.is_empty());
        key(editor, "cmd-v", window, cx);
        assert_eq!(editor.value, "first");
        editor.secret = true;
        editor.set("sensitive", cx);
        let mut range = None;
        assert!(
            editor
                .text_for_range(0..3, &mut range, window, cx)
                .is_none()
        );
        key(editor, "cmd-a", window, cx);
        key(editor, "cmd-c", window, cx);
        key(editor, "cmd-x", window, cx);
        assert!(editor.value.is_empty());
        key(editor, "cmd-v", window, cx);
        assert_eq!(editor.value, "first");
        editor.replace_and_mark_text_in_range(None, "正在输入", None, window, cx);
        let before = editor.value.clone();
        key(editor, "backspace", window, cx);
        assert_eq!(editor.value, before);
        editor.unmark_text(window, cx);
        editor.replace_text_in_range(None, "!", window, cx);
        assert!(editor.value.ends_with('!'));
    })
    .unwrap();
    assert_eq!(
        context.read_from_clipboard().unwrap().text().as_deref(),
        Some("first")
    );
    context.quit();
}

#[::core::prelude::v1::test]
fn text_limits_and_cursor_mapping_before_first_paint() {
    let mut context = TestAppContext::single();
    let view = context.add_window(|_, cx| Editor::new("body", true, false, cx));
    view.update(&mut context, |e, _, cx| {
        e.set("abc", cx);
        e.insert(&"x".repeat(2_000_000), cx);
        assert_eq!(e.value, "abc");
        for _ in 0..70 {
            e.insert("😀", cx);
        }
        assert_eq!(e.history.len(), 60);
        assert_eq!(e.index_for(point(px(1.), px(1_000_000.))), e.value.len());
        assert_eq!(e.point_for(usize::MAX).x, e.origin.x);
        e.undo(false, cx);
        assert_eq!(e.value.chars().count(), 72);
        e.undo(true, cx);
        assert_eq!(e.value.chars().count(), 73);
    })
    .unwrap();
    context.quit();
}
