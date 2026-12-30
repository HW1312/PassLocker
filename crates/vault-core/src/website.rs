use url::{Host, Position, Url};

use crate::{Entry, VaultData};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    SameHost,
    SameDomain,
}

pub struct Website(Url);

impl Website {
    pub fn parse(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok()?;
        (matches!(url.scheme(), "http" | "https") && url.host().is_some()).then_some(Self(url))
    }

    fn saved(address: &str) -> Option<Self> {
        let address = address.trim();
        if address.contains("://") {
            Self::parse(address)
        } else {
            Self::parse(&format!("https://{address}"))
        }
    }

    pub fn fit(&self, saved_address: &str) -> Option<Fit> {
        let saved = Self::saved(saved_address)?;
        if self.0.scheme() == "http" && saved.0.scheme() != "http" && !self.is_this_computer() {
            return None;
        }
        let same_port = self.0.port() == saved.0.port();
        match (self.0.host()?, saved.0.host()?) {
            (Host::Domain(shown), Host::Domain(known)) => {
                let (shown, known) = (without_www(shown), without_www(known));
                if shown == known && same_port {
                    return Some(Fit::SameHost);
                }
                let domain = psl::domain_str(shown)?;
                (psl::domain_str(known) == Some(domain)).then_some(Fit::SameDomain)
            }
            (shown, known) => (shown == known && same_port).then_some(Fit::SameHost),
        }
    }

    pub fn fit_of(&self, entry: &Entry) -> Option<Fit> {
        entry.websites().filter_map(|saved| self.fit(saved)).min()
    }

    pub fn is_encrypted(&self) -> bool {
        self.0.scheme() == "https" || self.is_this_computer()
    }

    pub fn host(&self) -> String {
        without_www(self.0.host_str().unwrap_or_default()).to_owned()
    }

    pub fn origin(&self) -> String {
        self.0[..Position::BeforePath].to_owned()
    }

    fn is_this_computer(&self) -> bool {
        match self.0.host() {
            Some(Host::Domain(name)) => name == "localhost",
            Some(Host::Ipv4(address)) => address.is_loopback(),
            Some(Host::Ipv6(address)) => address.is_loopback(),
            None => false,
        }
    }
}

pub fn domain(address: &str) -> Option<String> {
    let website = Website::saved(address)?;
    let host = website.host();
    let owned = match website.0.host()? {
        Host::Domain(_) => psl::domain_str(&host),
        Host::Ipv4(_) | Host::Ipv6(_) => None,
    };
    Some(owned.unwrap_or(&host).to_owned())
}

fn without_www(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

impl VaultData {
    pub fn logins_for(&self, website: &Website) -> Vec<&Entry> {
        let mut found: Vec<_> = self
            .active()
            .filter(|entry| !entry.is_secret())
            .filter_map(|entry| Some((website.fit_of(entry)?, entry)))
            .collect();
        found.sort_by_cached_key(|(fit, entry)| {
            (
                *fit,
                !entry.favorite,
                entry.title.to_lowercase(),
                entry.username.to_lowercase(),
            )
        });
        found.into_iter().map(|(_, entry)| entry).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EntryKind;

    fn fit(page: &str, saved: &str) -> Option<Fit> {
        Website::parse(page).unwrap().fit(saved)
    }

    #[test]
    fn logins_belong_to_their_own_domain() {
        let page = "https://accounts.example.com/login?next=/";
        for saved in ["https://accounts.example.com", "accounts.example.com/x"] {
            assert_eq!(fit(page, saved), Some(Fit::SameHost));
        }
        for saved in ["example.com", "https://www.example.com", "shop.example.com"] {
            assert_eq!(fit(page, saved), Some(Fit::SameDomain));
        }
        assert_eq!(
            fit("https://www.example.com", "example.com"),
            Some(Fit::SameHost)
        );
        assert_eq!(
            fit("https://EXAMPLE.com", "Example.com"),
            Some(Fit::SameHost)
        );
    }

    #[test]
    fn lookalike_websites_get_nothing() {
        for page in [
            "https://example.com.evil.test",
            "https://evil-example.com",
            "https://example.org",
            "https://example.com@evil.test",
            "https://evil.test/example.com",
            "https://evil.test/?https://example.com",
            "https://ex\u{430}mple.com",
        ] {
            assert_eq!(fit(page, "https://example.com"), None, "{page}");
        }
    }

    #[test]
    fn strangers_below_a_shared_suffix_stay_apart() {
        assert_eq!(fit("https://evil.github.io", "https://me.github.io"), None);
        assert_eq!(fit("https://evil.co.uk", "https://shop.co.uk"), None);
        assert_eq!(fit("https://evil.co.uk", "co.uk"), None);
    }

    #[test]
    fn unencrypted_pages_only_get_logins_saved_for_them() {
        assert_eq!(fit("http://example.com", "https://example.com"), None);
        assert_eq!(fit("http://example.com", "example.com"), None);
        assert_eq!(
            fit("http://router.lan", "http://router.lan"),
            Some(Fit::SameHost)
        );
        assert_eq!(
            fit("https://example.com", "http://example.com"),
            Some(Fit::SameHost)
        );
        assert_eq!(
            fit("http://localhost:3000", "localhost:3000"),
            Some(Fit::SameHost)
        );
    }

    #[test]
    fn addresses_without_a_domain_must_be_identical() {
        assert_eq!(
            fit("http://192.168.1.1", "http://192.168.1.1"),
            Some(Fit::SameHost)
        );
        assert_eq!(fit("http://192.168.1.2", "http://192.168.1.1"), None);
        assert_eq!(fit("http://localhost:3000", "http://localhost:4000"), None);
        assert_eq!(fit("https://intranet", "https://other"), None);
    }

    #[test]
    fn other_addresses_are_never_websites() {
        for page in [
            "chrome://settings",
            "file:///C:/x.html",
            "about:blank",
            "",
            "x",
        ] {
            assert!(Website::parse(page).is_none(), "{page}");
        }
        assert_eq!(fit("https://example.com", "android://x@com.example/"), None);
        assert_eq!(fit("https://example.com", ""), None);
    }

    #[test]
    fn every_website_of_a_login_counts() {
        let mut entry = Entry::new("Shop", 1).unwrap();
        entry.url = "https://shop.de".into();
        entry.more_urls = vec!["https://www.shop.com".into(), "id.shop.de".into()];
        let fit = |page: &str| Website::parse(page).unwrap().fit_of(&entry);
        assert_eq!(fit("https://shop.com/login"), Some(Fit::SameHost));
        assert_eq!(fit("https://id.shop.de"), Some(Fit::SameHost));
        assert_eq!(fit("https://pay.shop.com"), Some(Fit::SameDomain));
        assert_eq!(fit("https://shop.net"), None);
        assert_eq!(fit("http://shop.com"), None);
    }

    #[test]
    fn a_domain_is_the_part_somebody_owns() {
        assert_eq!(
            domain("https://my.shop.co.uk/x").as_deref(),
            Some("shop.co.uk")
        );
        assert_eq!(domain("shop.test").as_deref(), Some("shop.test"));
        assert_eq!(domain("http://192.168.1.1").as_deref(), Some("192.168.1.1"));
        assert_eq!(domain(""), None);
    }

    #[test]
    fn only_active_logins_are_offered_and_exact_hits_come_first() {
        let mut data = VaultData::default();
        let mut add = |title: &str, url: &str, change: fn(&mut Entry)| {
            let mut entry = Entry::new(title, 1).unwrap();
            entry.url = url.into();
            change(&mut entry);
            data.upsert(entry, 1);
        };
        add("A other host", "shop.example.com", |_| {});
        add("B exact", "example.com", |_| {});
        add("C deleted", "example.com", |entry| {
            entry.deleted_at = Some(1)
        });
        add("D key", "example.com", |entry| {
            entry.kind = EntryKind::ApiKey
        });
        add("E elsewhere", "example.org", |_| {});
        let website = Website::parse("https://example.com/login").unwrap();
        let titles: Vec<_> = data
            .logins_for(&website)
            .into_iter()
            .map(|entry| entry.title.as_str())
            .collect();
        assert_eq!(titles, ["B exact", "A other host"]);
    }
}
