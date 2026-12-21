//! Single-process durable log. Only a complete, synced rename is visible on replay.
use anyhow::{Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

pub struct Store {
    root: PathBuf,
    _lock: File,
}
impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join("owner"))?;
        lock.try_lock()?;
        File::open(root)?.sync_all()?;
        Ok(Self {
            root: root.to_owned(),
            _lock: lock,
        })
    }

    pub fn load<T: DeserializeOwned>(&self) -> Result<Vec<T>> {
        let mut paths = fs::read_dir(&self.root)?
            .map(|e| Ok(e?.path()))
            .collect::<Result<Vec<_>>>()?;
        paths.retain(|p| p.extension().is_some_and(|e| e == "record"));
        paths.sort();
        paths
            .iter()
            .enumerate()
            .map(|(i, p)| {
                ensure!(p == &self.record(i as u64 + 1), "missing journal revision");
                let data = fs::read(p)?;
                ensure!(data.len() > 32, "short journal record");
                let (hash, body) = data.split_at(32);
                ensure!(
                    hash == &Sha256::digest(body)[..],
                    "journal checksum mismatch"
                );
                Ok(serde_json::from_slice(body)?)
            })
            .collect()
    }
    fn record(&self, n: u64) -> PathBuf {
        self.root.join(format!("{n:020}.record"))
    }
    pub fn commit(&self, n: u64, record: &impl Serialize) -> Result<()> {
        let body = serde_json::to_vec(record)?;
        let mut bytes = Sha256::digest(&body).to_vec();
        bytes.extend(body);
        publish(&self.record(n), &bytes)
    }
}

fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("pending");
    let mut file = File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    File::open(path.parent().unwrap())?.sync_all()?;
    Ok(())
}

/// A separate synthetic processor remembers the result even if its reply is lost.
pub fn fake(root: &Path, id: meridian_airline::booking::ActionId) -> Result<u64> {
    let path = root.join(format!("{}-{:?}.fake", id.0, id.1));
    if !path.try_exists()? {
        publish(&path, &id.0.to_le_bytes())?;
    }
    let result = u64::from_le_bytes(
        fs::read(path)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("bad provider receipt"))?,
    );
    ensure!(result == id.0, "wrong provider receipt");
    Ok(result)
}
