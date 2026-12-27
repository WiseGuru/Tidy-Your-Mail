//! Mail that Apple's Hide My Email forwarded. Apple puts an address of its own at
//! icloud.com in place of the sender's, so real mail looks like an imitation.

use crate::phishing::{domain_of, read_icloud_auth, Auth, ICLOUD_CHECKS};
use crate::source::Header;

const MAX_HOST: usize = 100;

/// Who sent the message before Apple changed the address.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Original {
    /// Only the host, because the sender picks the rest of the address.
    pub host: String,
    /// What Apple's own check of that address found.
    pub check: Auth,
}

/// None unless the mail service confirmed that Apple sent it, and Apple's header names
/// the same sender as the address Apple made: anyone can write that header.
pub(crate) fn original(headers: &[Header], from_email: &str, check: Auth) -> Option<Original> {
    let made = from_email.strip_suffix("@icloud.com").filter(|_| check == Auth::Pass)?;
    let mut notes = headers.iter().filter(|h| h.name.eq_ignore_ascii_case("X-ICLOUD-HME"));
    let (note, None) = (notes.next()?, notes.next()) else { return None };
    let sender = note.value.split(';').find_map(|part| part.trim().strip_prefix("s="))?.trim().to_lowercase();
    let (_, host) = sender.rsplit_once('@')?;
    let is_plain = host.len() <= MAX_HOST && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !is_plain || domain_of(&sender).is_none() || !is_made_from(made, &sender) {
        return None;
    }
    // Apple's results are below those of the service it forwarded to, and above the sender's.
    let is_apples = |h: &&Header| h.name.eq_ignore_ascii_case("Authentication-Results") && ICLOUD_CHECKS.contains(&h.value.split(';').next().unwrap_or("").trim());
    let from_apple = headers.iter().skip_while(|h| !is_apples(h)).filter(|h| ["authentication-results", "received"].contains(&h.name.to_lowercase().as_str()));
    let check = read_icloud_auth(from_apple.map(|h| (h.name.as_str(), h.value.as_str())), &sender);
    Some(Original { host: host.to_string(), check })
}

/// Whether `made` is `news_at_shop_example_` for `news@shop.example`, and then one or two codes.
fn is_made_from(made: &str, sender: &str) -> bool {
    let plain = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect::<String>();
    let codes = plain(made).strip_prefix(&format!("{}_", plain(&sender.replace('@', "_at_")))).map(str::to_string);
    // With more parts, the rest is the end of a longer address.
    codes.is_some_and(|codes| codes.split('_').count() <= 2 && codes.split('_').all(|code| code.len() >= 6))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const FROM: &str = "news_at_mail_shop_example_12ab34cd56ef78_9f8e7d6c@icloud.com";
    const NOTE: &str = "p=hidden_word.0x@icloud.com; d=popup.example; f=me@home.example; r=to; s=news@mail.shop.example";

    /// The order of the headers in real mail that was forwarded to Fastmail.
    pub(crate) fn forwarded(dmarc: &str, note: &str, from_sender: &[(&str, &str)]) -> Vec<Header> {
        let apple = [
            ("Authentication-Results", "mx1.messagingengine.com; dkim=fail header.d=mail.shop.example; dkim=pass header.d=icloud.com; dmarc=pass header.from=icloud.com"),
            ("Received", "from outbound.pv.icloud.com by mx1.messagingengine.com"),
            ("Received", "from out.shop.example by p00-icloudmta-smtpin"),
            ("Authentication-Results", "bimi.icloud.com; bimi=none"),
            ("X-ARC-Info", "policy=fail"),
            ("Authentication-Results", "arc.icloud.com; arc=none"),
            ("Authentication-Results", dmarc),
            ("Authentication-Results", "dkim-verifier.icloud.com; dkim=none"),
            ("Authentication-Results", "spf.icloud.com; spf=none"),
        ];
        let note = ("X-ICLOUD-HME", note);
        let all = apple.iter().chain(from_sender).chain([&note]);
        all.map(|(name, value)| Header { name: name.to_string(), value: value.to_string() }).collect()
    }
    fn dmarc(result: &str) -> String {
        format!("dmarc.icloud.com; dmarc={result} header.from=mail.shop.example")
    }
    /// As it arrives if Apple confirmed the sender.
    pub(crate) fn confirmed() -> Vec<Header> {
        forwarded(&dmarc("pass"), NOTE, &[])
    }

    #[test]
    fn the_original_sender_is_found_with_apples_check() {
        for (result, check) in [("pass", Auth::Pass), ("fail", Auth::Fail), ("none", Auth::Unclear)] {
            let found = original(&forwarded(&dmarc(result), NOTE, &[]), FROM, Auth::Pass);
            assert_eq!(found, Some(Original { host: "mail.shop.example".into(), check }), "{result}");
        }
        assert!(original(&confirmed(), "news_at_mail_shop_example_12ab34cd56ef78@icloud.com", Auth::Pass).is_some(), "one code");
    }

    #[test]
    fn a_check_written_by_the_sender_is_ignored() {
        let pass = dmarc("pass");
        let forged = [("Authentication-Results", pass.as_str()), ("Authentication-Results", "spf.icloud.com; spf=pass")];
        assert_eq!(original(&forwarded(&dmarc("fail"), NOTE, &forged), FROM, Auth::Pass).unwrap().check, Auth::Fail);
        assert_eq!(original(&forwarded(&dmarc("none"), NOTE, &forged), FROM, Auth::Pass).unwrap().check, Auth::Unclear);
        let other = "dmarc.icloud.com; dmarc=pass header.from=evil.example";
        assert_eq!(original(&forwarded(other, NOTE, &[]), FROM, Auth::Pass).unwrap().check, Auth::Unclear);
    }

    #[test]
    fn nothing_is_said_unless_the_address_and_the_header_agree() {
        for check in [Auth::Fail, Auth::Unclear, Auth::Untrusted, Auth::Missing] {
            assert_eq!(original(&confirmed(), FROM, check), None, "{check:?}");
        }
        for from in [
            "ann@icloud.com", "news@mail.shop.example", "news_at_mail_shop_example@icloud.com", "news_at_mail_shop_example_@icloud.com",
            "news_at_mail_shop_example_evil_example_12ab34cd56ef78@icloud.com", "news_at_mail_shop_example_12ab34cd56ef78_9f8e7d6c@icloud.com.evil.example",
        ] {
            assert_eq!(original(&confirmed(), from, Auth::Pass), None, "{from}");
        }
        for note in ["", "s=", "s=news", "s=news@evil.example", "s=news@mail.shop.example is safe", "p=a@icloud.com"] {
            assert_eq!(original(&forwarded(&dmarc("pass"), note, &[]), FROM, Auth::Pass), None, "{note}");
        }
        let two = forwarded(&dmarc("pass"), NOTE, &[("x-icloud-hme", NOTE)]);
        assert_eq!(original(&two, FROM, Auth::Pass), None, "one of them is the sender's");
    }
}
