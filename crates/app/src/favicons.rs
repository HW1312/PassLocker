use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use gpui_kit::RenderImage;
use image::{Frame, ImageFormat, ImageReader};
use rusqlite::{Connection, MAIN_DB};
use vault_core::import::site;

const MAX_DATABASE: u64 = 200 * 1024 * 1024;
const MAX_SIDE: u32 = 512;
const WANTED_SIDE: u32 = 32;

pub type Icons = HashMap<String, Arc<RenderImage>>;

type Rank = (bool, usize);

pub fn load(databases: &[PathBuf], hosts: &HashSet<String>) -> Icons {
    let mut best: HashMap<String, (Rank, Vec<u8>)> = HashMap::new();
    for path in databases {
        let small_enough = std::fs::metadata(path).is_ok_and(|info| info.len() <= MAX_DATABASE);
        let Some(bytes) = small_enough.then(|| std::fs::read(path).ok()).flatten() else {
            continue;
        };
        for (host, rank, icon) in read(bytes, hosts).unwrap_or_default() {
            if best.get(&host).is_none_or(|(known, _)| rank < *known) {
                best.insert(host, (rank, icon));
            }
        }
    }
    best.into_iter()
        .filter_map(|(host, (_, icon))| Some((host, decode(&icon)?)))
        .collect()
}

fn read(
    mut database: Vec<u8>,
    hosts: &HashSet<String>,
) -> rusqlite::Result<Vec<(String, Rank, Vec<u8>)>> {
    if let Some(versions) = database.get_mut(18..20) {
        versions.fill(1);
    }
    let mut connection = Connection::open_in_memory()?;
    let length = database.len();
    connection.deserialize_read_exact(MAIN_DB, database.as_slice(), length, true)?;

    let mut best: HashMap<&String, (Rank, i64)> = HashMap::new();
    let mut pages = connection.prepare("SELECT page_url, icon_id FROM icon_mapping")?;
    let mut rows = pages.query([])?;
    while let Some(row) = rows.next()? {
        let Ok(url) = row.get_ref(0)?.as_str() else {
            continue;
        };
        let (page, icon) = (site(url), row.get(1)?);
        let mut offer = |host, related| {
            let rank = (related, url.len());
            if best.get(host).is_none_or(|(known, _)| rank < *known) {
                best.insert(host, (rank, icon));
            }
        };
        if let Some(host) = hosts.get(&page) {
            offer(host, false);
        }
        for host in hosts.iter().filter(|host| related(host, &page)) {
            offer(host, true);
        }
    }

    let mut bitmap = connection.prepare(
        "SELECT image_data FROM favicon_bitmaps
         WHERE icon_id = ?1 AND length(image_data) > 0
         ORDER BY width < ?2, abs(width - ?2) LIMIT 1",
    )?;
    Ok(best
        .into_iter()
        .filter_map(|(host, (rank, icon))| {
            let bytes = bitmap
                .query_row((icon, WANTED_SIDE), |row| row.get(0))
                .ok()?;
            Some((host.clone(), rank, bytes))
        })
        .collect())
}

fn related(a: &str, b: &str) -> bool {
    let below = |sub: &str, parent: &str| {
        parent.contains('.')
            && sub
                .strip_suffix(parent)
                .is_some_and(|rest| rest.ends_with('.'))
    };
    below(a, b) || below(b, a)
}

fn decode(png: &[u8]) -> Option<Arc<RenderImage>> {
    let mut reader = ImageReader::with_format(std::io::Cursor::new(png), ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let mut pixels = reader.decode().ok()?.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rusqlite::{Connection, MAIN_DB};

    use super::{decode, read, related};

    fn database() -> Vec<u8> {
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE icon_mapping(id INTEGER PRIMARY KEY, page_url TEXT, icon_id INTEGER);
                 CREATE TABLE favicon_bitmaps(
                     id INTEGER PRIMARY KEY, icon_id INTEGER, image_data BLOB, width INTEGER);
                 INSERT INTO icon_mapping(page_url, icon_id) VALUES
                     ('https://shop.test/a/long/path', 1), ('https://www.shop.test/', 2),
                     ('https://login.bank.test/', 3), ('https://notbank.test/', 1);
                 INSERT INTO favicon_bitmaps(icon_id, image_data, width) VALUES
                     (1, x'01', 32), (2, x'10', 16), (2, x'20', 32), (2, x'40', 64),
                     (3, x'03', 16);",
            )
            .unwrap();
        connection.serialize(MAIN_DB).unwrap().to_vec()
    }

    #[test]
    fn finds_the_icon_of_the_site_in_a_fitting_size() {
        let hosts = HashSet::from(["shop.test", "bank.test", "else.test"].map(String::from));
        let mut database = database();
        database[18..20].fill(2);
        let mut found: Vec<_> = read(database, &hosts)
            .unwrap()
            .into_iter()
            .map(|(host, (related, _), icon)| (host, related, icon))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                ("bank.test".to_owned(), true, vec![3]),
                ("shop.test".to_owned(), false, vec![0x20]),
            ]
        );
    }

    #[test]
    fn broken_files_are_harmless() {
        let hosts = HashSet::from(["shop.test".to_owned()]);
        assert!(read(Vec::new(), &hosts).is_err());
        assert!(read(b"not a database at all, really".to_vec(), &hosts).is_err());
        let mut cut = database();
        cut.truncate(cut.len() / 2);
        let _ = read(cut, &hosts);
        assert!(decode(b"not a png").is_none());
    }

    #[test]
    fn only_real_subdomains_are_related() {
        assert!(related("login.bank.test", "bank.test"));
        assert!(related("bank.test", "login.bank.test"));
        assert!(!related("notbank.test", "bank.test"));
        assert!(!related("bank.test", "bank.test"));
        assert!(!related("shop.test", "test"));
    }
}
