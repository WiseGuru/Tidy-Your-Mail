//! Where to sign in, and what to call the service when something goes wrong.

use super::{Reader, Trouble};
use crate::problem::{Kind, Problem};
use crate::Provider;

/// Everything a connection needs to be made again.
#[derive(Clone)]
pub(crate) struct Login {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub words: &'static Words,
}

impl Login {
    pub(crate) fn connect(&self) -> Result<Reader, Trouble> {
        Reader::connect(&self.host, self.port, &self.user, &self.password)
    }
}

/// How messages to the person name a mail service.
#[derive(Debug)]
pub(crate) struct Words {
    /// At the start of a sentence: "iCloud didn't answer".
    pub name: &'static str,
    /// The same, for the mail part of a larger service.
    pub service: &'static str,
    /// Inside a sentence: "isn't in iCloud Mail".
    pub place: &'static str,
    wrong_sign_in: &'static str,
}

const ICLOUD: Words = Words {
    name: "iCloud",
    service: "iCloud Mail",
    place: "iCloud Mail",
    wrong_sign_in: "iCloud didn't accept the address or the password. Use an app-specific password, not the one for your Apple Account. If you changed your Apple Account password, make a new one. If this address is an extra one, an alias, type your main iCloud address.",
};

#[cfg(feature = "phone")]
const GMAIL: Words = Words {
    name: "Gmail",
    service: "Gmail",
    place: "Gmail",
    wrong_sign_in: "Gmail didn't accept the address or the password. Use an app password, not the one for your Google Account. If you changed your Google password, make a new one.",
};
#[cfg(feature = "phone")]
const YAHOO: Words = Words {
    name: "Yahoo",
    service: "Yahoo Mail",
    place: "Yahoo Mail",
    wrong_sign_in: "Yahoo didn't accept the address or the password. Use an app password, not the one for your Yahoo account.",
};
#[cfg(feature = "phone")]
const OTHER: Words = Words {
    name: "Your mail service",
    service: "Your mail service",
    place: "your mail service",
    wrong_sign_in: "Your mail service didn't accept the address or the password. Some services need an app password, or have to be told to allow other mail apps.",
};

impl Words {
    pub(crate) fn of(provider: Provider) -> &'static Words {
        match provider {
            #[cfg(feature = "phone")]
            Provider::Gmail => &GMAIL,
            #[cfg(feature = "phone")]
            Provider::Yahoo => &YAHOO,
            #[cfg(feature = "phone")]
            Provider::Other => &OTHER,
            // Fastmail and, on the desktop, Gmail are asked in other ways, which have words of their own.
            _ => &ICLOUD,
        }
    }

    pub(crate) fn explain(&self, trouble: Trouble) -> String {
        let name = self.name;
        match trouble {
            Trouble::SignIn => self.wrong_sign_in.into(),
            Trouble::Refused => format!("{name} didn't answer a request to read mail. Try again in a few minutes."),
            Trouble::Lost => format!("Couldn't reach {}, or it took too long to answer. Check the internet connection, then try again.", self.lowercase_name()),
            Trouble::Unreadable => format!("{name} sent an answer this app couldn't read."),
            #[cfg(feature = "phone")]
            Trouble::Untrusted => format!("The mail server of {} couldn't prove that it is the right one, so the password wasn't sent. This app only accepts servers with a public certificate.", self.lowercase_name()),
        }
    }

    /// For something that hasn't changed any mail, so that it can be tried again.
    pub(crate) fn problem(&self, trouble: Trouble) -> Problem {
        let kind = match trouble {
            Trouble::SignIn => Kind::SignIn,
            Trouble::Lost => Kind::Offline,
            _ => Kind::Refused,
        };
        Problem::new(kind, self.explain(trouble))
    }

    fn lowercase_name(&self) -> &str {
        // Only a service without a name of its own reads differently inside a sentence.
        if self.name.starts_with("Your ") { self.place } else { self.name }
    }
}
