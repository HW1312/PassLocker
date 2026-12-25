use data_encoding::BASE64;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{EntryId, Error, Result, Secret, VaultData};

pub const LARGEST_FILE: usize = 5 * 1024 * 1024;
pub const ROOM_FOR_FILES: usize = 10 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    content: Secret,
}

impl Attachment {
    pub fn new(name: impl Into<String>, bytes: &[u8]) -> Result<Self> {
        if bytes.len() > LARGEST_FILE {
            return Err(Error::Attachment("A file can have at most 5 MB."));
        }
        Ok(Self {
            name: name.into(),
            content: Secret::new(BASE64.encode(bytes)),
        })
    }

    pub fn bytes(&self) -> Result<Zeroizing<Vec<u8>>> {
        BASE64
            .decode(self.content.expose().as_bytes())
            .map(Zeroizing::new)
            .map_err(|_| Error::Damaged)
    }

    pub fn size(&self) -> usize {
        let content = self.content.expose();
        let padding = content.bytes().rev().take_while(|byte| *byte == b'=');
        (content.len() / 4 * 3).saturating_sub(padding.count())
    }
}

impl VaultData {
    pub fn check_room(&self, id: EntryId, files: &[Attachment]) -> Result<()> {
        let others = self
            .active()
            .chain(self.trashed())
            .filter(|entry| entry.id != id)
            .flat_map(|entry| &entry.files);
        if others.chain(files).map(Attachment::size).sum::<usize>() > ROOM_FOR_FILES {
            return Err(Error::Attachment(
                "All files together can have at most 10 MB.",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;

    #[test]
    fn files_come_back_unchanged() {
        for length in [0, 1, 2, 3, 4, 1000] {
            let bytes: Vec<u8> = (0..length).map(|n| n as u8).collect();
            let file = Attachment::new("codes.pdf", &bytes).unwrap();
            assert_eq!(file.size(), length);
            let json = serde_json::to_string(&file).unwrap();
            let read: Attachment = serde_json::from_str(&json).unwrap();
            assert_eq!(read.bytes().unwrap().as_slice(), bytes);
        }
        let broken: Attachment = serde_json::from_str(r#"{"name":"x","content":"?"}"#).unwrap();
        assert!(matches!(broken.bytes(), Err(Error::Damaged)));
    }

    #[test]
    fn files_stay_small_enough_to_save_quickly() {
        assert!(Attachment::new("big", &vec![0; LARGEST_FILE + 1]).is_err());
        let big = Attachment::new("big", &vec![0; LARGEST_FILE]).unwrap();
        let mut data = VaultData::default();
        let mut entry = Entry::new("Passport", 1).unwrap();
        entry.files = vec![big.clone(), big.clone()];
        let id = entry.id;
        assert!(data.check_room(id, &entry.files).is_ok());
        data.upsert(entry.clone(), 1);
        assert!(data.check_room(id, &entry.files).is_ok());
        let more = Attachment::new("small", b"x").unwrap();
        let other = Entry::new("Other", 1).unwrap().id;
        assert!(data.check_room(other, std::slice::from_ref(&more)).is_err());
        data.move_to_trash(id, 2).unwrap();
        assert!(data.check_room(other, std::slice::from_ref(&more)).is_err());
        data.purge(id).unwrap();
        assert!(data.check_room(other, &[more]).is_ok());
    }
}
