use std::{fs, path::PathBuf};

use mapache_core::map::Shelf;

/// A folder of the phone. Without it, or without room in it, blocks last until they are closed.
pub struct Folder(pub PathBuf);

impl Shelf for Folder {
    fn names(&self) -> Vec<String> {
        let files = fs::read_dir(&self.0).into_iter().flatten().flatten();
        files
            .filter_map(|file| file.file_name().into_string().ok())
            .collect()
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.0.join(name)).ok()
    }

    fn write(&self, name: &str, bytes: &[u8]) -> bool {
        // iOS may stop the app halfway, and half a file must not pass for a block.
        let unfinished = self.0.join("unfinished");
        let is_written = fs::create_dir_all(&self.0)
            .and_then(|()| fs::write(&unfinished, bytes))
            .and_then(|()| fs::rename(&unfinished, self.0.join(name)))
            .is_ok();
        if !is_written {
            // It takes the little room that is left.
            let _ = fs::remove_file(&unfinished);
        }
        is_written
    }

    fn remove(&self, name: &str) {
        let _ = fs::remove_file(self.0.join(name));
    }
}
