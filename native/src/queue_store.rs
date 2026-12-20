use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub enum QueueStatus {
    #[default]
    Queued,
    Active,
    Paused,
    Saved,
    Skipped,
    Failed,
}

impl QueueStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Active => "Active",
            Self::Paused => "Paused",
            Self::Saved => "Saved",
            Self::Skipped => "Skipped",
            Self::Failed => "Failed",
        }
    }

    pub fn pending(self) -> bool {
        matches!(self, Self::Queued | Self::Active | Self::Paused)
    }
}

#[derive(Default, Deserialize, Serialize)]
pub struct QueueItem {
    pub settings: Value,
    pub title: String,
    pub status: QueueStatus,
    pub detail: String,
}

pub struct QueueStore {
    path: PathBuf,
    _lock: File,
}

impl QueueStore {
    pub fn open(folder: &Path) -> io::Result<(Self, Vec<(String, QueueItem)>)> {
        fs::create_dir_all(folder)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join("native-queue.lock"))?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => io::Error::new(
                io::ErrorKind::WouldBlock,
                "another YT-Duo window is using this queue",
            ),
            TryLockError::Error(error) => error,
        })?;
        let path = folder.join("native-queue.json");
        let mut rows: Vec<(String, QueueItem)> = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        rows.retain(|(_, item)| item.status.pending() || item.status == QueueStatus::Failed);
        for (_, item) in &mut rows {
            if item.status.pending() {
                item.status = QueueStatus::Paused;
                item.detail.clear();
            }
        }
        Ok((Self { path, _lock: lock }, rows))
    }

    pub fn save<'a>(
        &self,
        rows: impl Iterator<Item = (&'a String, &'a QueueItem)>,
    ) -> io::Result<()> {
        let rows: Vec<_> = rows
            .filter(|(_, item)| item.status.pending() || item.status == QueueStatus::Failed)
            .collect();
        // The staging file shares the destination volume. Publish only after its contents
        // are flushed, so an interrupted write leaves the previous checkpoint readable.
        let stage = self.path.with_extension("tmp");
        let mut output = BufWriter::new(File::create(&stage)?);
        serde_json::to_writer(&mut output, &rows)?;
        output.flush()?;
        output.get_ref().sync_all()?;
        drop(output);
        fs::rename(stage, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restores_unfinished_items_in_order_and_ignores_an_interrupted_write() {
        let folder = std::env::temp_dir().join(format!("ytduo-queue-test-{}", std::process::id()));
        let (store, rows) = QueueStore::open(&folder).unwrap();
        assert!(rows.is_empty());
        assert_eq!(
            QueueStore::open(&folder).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        let rows = [
            (
                "active".to_owned(),
                QueueItem {
                    settings: json!({"output_dir":"C:/Media","max_height":720,"numbered":false}),
                    title: "Video title".into(),
                    status: QueueStatus::Active,
                    ..Default::default()
                },
            ),
            (
                "saved".to_owned(),
                QueueItem {
                    status: QueueStatus::Saved,
                    ..Default::default()
                },
            ),
            (
                "queued".to_owned(),
                QueueItem {
                    status: QueueStatus::Queued,
                    ..Default::default()
                },
            ),
            (
                "failed".to_owned(),
                QueueItem {
                    status: QueueStatus::Failed,
                    detail: "Retry me".into(),
                    ..Default::default()
                },
            ),
        ];
        store
            .save(rows.iter().map(|(url, item)| (url, item)))
            .unwrap();
        store
            .save(rows.iter().map(|(url, item)| (url, item)))
            .unwrap();
        fs::write(store.path.with_extension("tmp"), b"[[unfinished").unwrap();
        drop(store);

        let (store, restored) = QueueStore::open(&folder).unwrap();
        assert_eq!(
            restored
                .iter()
                .map(|(url, _)| url.as_str())
                .collect::<Vec<_>>(),
            ["active", "queued", "failed"]
        );
        assert_eq!(restored[0].1.title, "Video title");
        assert_eq!(restored[0].1.settings, rows[0].1.settings);
        assert_eq!(restored[0].1.status, QueueStatus::Paused);
        assert_eq!(restored[1].1.status, QueueStatus::Paused);
        assert_eq!(restored[2].1.status, QueueStatus::Failed);
        assert_eq!(restored[2].1.detail, "Retry me");
        store.save(std::iter::empty()).unwrap();
        drop(store);
        let (store, restored) = QueueStore::open(&folder).unwrap();
        assert!(restored.is_empty());
        drop(store);
        for name in ["native-queue.json", "native-queue.lock"] {
            fs::remove_file(folder.join(name)).unwrap();
        }
        fs::remove_dir(folder).unwrap();
    }
}
