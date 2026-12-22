use anyhow::Result;
use window_core::{UndoEntry, WindowHistory, WindowOps};

const UNDO_CAP: usize = 32;

#[derive(Default)]
pub struct History {
    entries: Vec<UndoEntry>,
}

impl History {
    fn push(&mut self, entry: UndoEntry) {
        if self.entries.len() == UNDO_CAP {
            self.entries.remove(0);
        }
        self.entries.push(entry);
    }

    pub fn undo<P: WindowOps>(&mut self, p: &P) -> Result<()> {
        let Some(entry) = self.entries.pop() else {
            anyhow::bail!("nothing to undo");
        };
        if entry.minimized {
            if p.window_rect(entry.id).is_none() {
                anyhow::bail!("that window is gone");
            }
            return p.restore(entry.id);
        }
        if !p.is_zonable(entry.id) {
            anyhow::bail!("that window is gone");
        }
        let Some(prev) = entry.prev else {
            return Ok(());
        };
        p.move_window(entry.id, prev)
    }
}

impl WindowHistory for History {
    fn record(&mut self, entry: UndoEntry) {
        self.push(entry);
    }
}
