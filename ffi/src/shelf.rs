use std::{fs, path::PathBuf};

use mapache_core::map::Shelf;

/// A folder of the phone. Without it, or without room in it, blocks last until they are closed.
pub struct Folder(pub PathBuf);

impl Shelf for Folder {
    fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.0.join(name)).ok()
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        // iOS may stop the app halfway, and half a file must not pass for a block.
        let unfinished = self.0.join("unfinished");
        let _ = fs::create_dir_all(&self.0)
            .and_then(|()| fs::write(&unfinished, bytes))
            .and_then(|()| fs::rename(&unfinished, self.0.join(name)));
    }

    fn remove(&self, name: &str) {
        let _ = fs::remove_file(self.0.join(name));
    }
}
