//! Builds the address that opens a message in the mail service's own web page.
//! Neither Fastmail nor Gmail documents these formats: see FR-4 in docs/ROADMAP.md.
//! For iCloud none is known, so the address opens the mailbox: see FR-6 there.

use crate::{Mailbox, Message, Provider};
use reqwest::Url;

/// Ids come from the mail service and go into addresses and requests. Anything but
/// a plain one is never used.
pub(crate) fn plain(id: &str) -> Option<&str> {
    let ok = !id.is_empty() && id.len() <= 255 && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    ok.then_some(id)
}

pub(crate) fn address(mailbox: &Mailbox, m: &Message) -> Option<String> {
    let id = plain(&m.id)?;
    let mut url = match mailbox.provider {
        Provider::Fastmail => {
            let mut url = Url::parse("https://app.fastmail.com/").ok()?;
            url.set_path(&format!("mail/Inbox/{}.{id}", plain(&m.thread_id)?));
            let account = plain(&mailbox.web_account)?;
            url.query_pairs_mut().append_pair("u", account.strip_prefix('u').unwrap_or(account));
            url
        }
        Provider::Gmail => {
            let mut url = Url::parse("https://mail.google.com/mail/").ok()?;
            // Named, not numbered: "/u/0/" is whichever account signed in first.
            url.query_pairs_mut().append_pair("authuser", &mailbox.web_account);
            url
        }
        Provider::ICloud => Url::parse("https://www.icloud.com/mail/").ok()?,
        // The phone shows mail itself.
        #[cfg(feature = "phone")]
        Provider::Yahoo | Provider::Other => return None,
    };
    if mailbox.provider == Provider::Gmail {
        // "All mail" leaves Spam out.
        url.set_fragment(Some(&format!("{}/{id}", if m.spam { "spam" } else { "all" })));
    }
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mailbox(provider: Provider, web_account: &str) -> Mailbox {
        Mailbox { provider, web_account: web_account.into(), ..Default::default() }
    }
    fn message(id: &str, thread_id: &str) -> Message {
        Message { id: id.into(), thread_id: thread_id.into(), ..Default::default() }
    }

    #[test]
    fn addresses_name_the_message_and_the_account() {
        let fastmail = mailbox(Provider::Fastmail, "u12ab");
        assert_eq!(address(&fastmail, &message("M1", "T2")).unwrap(), "https://app.fastmail.com/mail/Inbox/T2.M1?u=12ab");
        let gmail = mailbox(Provider::Gmail, "a+b@gmail.example");
        let mut m = message("18c", "");
        assert_eq!(address(&gmail, &m).unwrap(), "https://mail.google.com/mail/?authuser=a%2Bb%40gmail.example#all/18c");
        m.spam = true;
        assert!(address(&gmail, &m).unwrap().ends_with("#spam/18c"));
        let icloud = mailbox(Provider::ICloud, "pat@icloud.com");
        assert_eq!(address(&icloud, &message("0a1b-7-12", "")).unwrap(), "https://www.icloud.com/mail/");
    }

    #[test]
    fn an_unusual_id_gets_no_address() {
        let fastmail = mailbox(Provider::Fastmail, "u1");
        for bad in ["", "../x", "a?b", "a#b", "a/b", "a b", "%2e", &"a".repeat(256)] {
            assert_eq!(address(&fastmail, &message(bad, "T1")), None, "{bad}");
            assert_eq!(address(&fastmail, &message("M1", bad)), None, "{bad}");
            assert_eq!(address(&mailbox(Provider::Gmail, "a@b.example"), &message(bad, "")), None, "{bad}");
        }
    }
}
