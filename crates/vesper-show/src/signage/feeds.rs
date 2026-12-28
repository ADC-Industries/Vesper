//! A feed's rows as the slides take them (the server reads them).

use protocol::SignageMapping;
use std::collections::BTreeMap;

/// A row: its values by column name.
pub type Row = BTreeMap<String, String>;

/// One row through the mapping: (when, title, body). A mapping left empty takes the first
/// column for the title.
pub fn mapped(row: &Row, m: &SignageMapping, columns: &[String]) -> (String, String, String) {
    let get = |c: &str| {
        if c.is_empty() {
            String::new()
        } else {
            row.get(c).cloned().unwrap_or_default()
        }
    };
    let mut title = get(&m.title);
    if m.title.is_empty() && m.body.is_empty() {
        title = columns
            .first()
            .and_then(|c| row.get(c))
            .cloned()
            .unwrap_or_default();
    }
    (get(&m.when), title, get(&m.body))
}
