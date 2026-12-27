//! Ephemeral store for the hidden UI test process only.
use anyhow::Result;
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
};
pub(super) fn isolated(name: &str, value: &str, op: i32) -> Result<Option<String>> {
    static ITEMS: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    let mut items = ITEMS.get_or_init(Default::default).lock().unwrap();
    match op {
        0 => return Ok(items.get(name).cloned()),
        1 => {
            items.insert(name.into(), value.into());
        }
        2 => {
            items.remove(name);
        }
        _ => anyhow::bail!("unexpected keyring operation"),
    }
    Ok(None)
}
