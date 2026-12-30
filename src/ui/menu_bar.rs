use super::*;
use native::MenuAction;

// Keep account identifiers, message content and server diagnostics out of the system menu.
fn menu_text(
    unread: usize,
    sync: Option<SyncState>,
    attention: bool,
    show: bool,
) -> (String, String) {
    let state = match sync {
        None => "本地邮箱",
        Some(SyncState::Connecting) => "正在连接",
        Some(SyncState::Syncing) => "同步中",
        Some(SyncState::Synced) => "已同步",
        Some(SyncState::Paused) => "同步暂停",
    };
    let summary = if unread == 0 {
        format!("暂无未读邮件 · {state}")
    } else {
        format!("收件箱 {unread} 封未读 · {state}")
    };
    if !show {
        return (String::new(), summary);
    }
    let count = match unread {
        0 => String::new(),
        1..=99 => unread.to_string(),
        _ => "99+".into(),
    };
    let mark = if attention || sync == Some(SyncState::Paused) {
        "!"
    } else if matches!(sync, Some(SyncState::Connecting | SyncState::Syncing)) {
        "↻"
    } else {
        ""
    };
    (format!("{count} {mark}").trim().to_owned(), summary)
}

impl Mailbox {
    pub(crate) fn install_menu_bar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = self.set_menu_bar(self.directory.icons, self.directory.menu_status, w, cx) {
            self.directory.icons = IconLocation::Dock;
            cx.set_activation_policy(ActivationPolicy::Regular);
            self.toast(&e.to_string(), true, None, cx);
        }
    }

    pub(super) fn set_menu_bar(
        &mut self,
        icons: IconLocation,
        menu_status: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        // Always establish a way back into the app before removing the previous one.
        let new_bar = (icons != IconLocation::Dock && self.menu_bar.is_none())
            .then(native::MenuBar::create)
            .transpose()?;
        let previous = self.directory.icons;
        if icons != previous || menu_status != self.directory.menu_status {
            let next = Directory {
                icons,
                menu_status,
                ..self.directory.clone()
            };
            next.save().context("无法保存菜单栏设置")?;
            self.directory = next;
        }
        if let Some((bar, rx)) = new_bar {
            self.menu_bar = Some(bar);
            cx.spawn_in(w, async move |this, cx| {
                while let Ok(action) = rx.recv().await {
                    if this
                        .update_in(cx, |app, w, cx| app.menu_action(action, w, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if (previous == IconLocation::MenuBar) != (icons == IconLocation::MenuBar) {
            cx.set_activation_policy(if icons == IconLocation::MenuBar {
                ActivationPolicy::Accessory
            } else {
                ActivationPolicy::Regular
            });
            cx.activate(true);
            w.activate_window();
            native::badge(self.unread);
        }
        if icons == IconLocation::Dock {
            self.menu_bar = None;
        }
        self.update_menu_bar();
        Ok(())
    }

    pub(super) fn update_menu_bar(&self) {
        let Some(bar) = &self.menu_bar else { return };
        let sync = self
            .workers
            .get(self.account())
            .filter(|_| self.remote())
            .map(|jobs| jobs.sync);
        let attention = !self.sync_issues.is_empty()
            || self
                .queue
                .iter()
                .any(|job| matches!(job.status.as_str(), "failed" | "verify" | "offline"));
        let (title, summary) = menu_text(self.unread, sync, attention, self.directory.menu_status);
        bar.update(
            &title,
            &summary,
            sync == Some(SyncState::Syncing),
            attention,
        );
    }

    pub(super) fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.dirty
            && let Err(e) = self.persist_draft(cx)
        {
            self.toast(&e.to_string(), true, None, cx);
            return false;
        }
        true
    }

    fn menu_action(&mut self, action: MenuAction, w: &mut Window, cx: &mut Context<Self>) {
        match action {
            MenuAction::Quit if self.can_close(cx) => return cx.quit(),
            MenuAction::Refresh if self.popup != Some(Popup::Server) => {
                return self.perform(Act::Refresh, w, cx);
            }
            _ => {}
        }
        cx.activate(true);
        w.activate_window();
        match action {
            MenuAction::Compose => self.perform(Act::Compose, w, cx),
            MenuAction::Outbox => self.perform(Act::Screen(Screen::Queue), w, cx),
            MenuAction::Settings => {
                if self.screen == Screen::Settings && self.draft.is_some() && !self.minimized {
                    self.perform(Act::Minimize, w, cx);
                }
                self.perform(Act::Preference(Preference::Appearance), w, cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::menu_text;
    use crate::runtime::SyncState::*;

    #[test]
    fn menu_status_keeps_the_exact_unread_count_in_the_menu() {
        let (icon, summary) = menu_text(104, Some(Paused), true, false);
        assert!(icon.is_empty());
        assert_eq!(summary, "收件箱 104 封未读 · 同步暂停");
        assert_eq!(menu_text(0, None, false, true).0, "");
        assert_eq!(menu_text(0, Some(Connecting), false, true).0, "↻");
        assert_eq!(menu_text(7, Some(Syncing), false, true).0, "7 ↻");
        assert_eq!(menu_text(99, Some(Synced), false, true).0, "99");
        assert_eq!(menu_text(100, Some(Synced), false, true).0, "99+");
        assert_eq!(menu_text(4, Some(Paused), false, true).0, "4 !");
        assert_eq!(menu_text(0, Some(Syncing), true, true).0, "!");
    }
}
