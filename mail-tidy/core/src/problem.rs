//! Why something with a mail service didn't work: a sentence for the person, and
//! what kind of problem it is, for code that has to decide what happens next.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The service doesn't accept the sign-in.
    SignIn,
    /// The service wasn't reached, or asked to wait. Nothing was changed, so trying again is safe.
    Offline,
    /// The message or folder isn't there any more.
    Gone,
    /// Anything else. Trying the same again wouldn't help, or could do something twice.
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub kind: Kind,
    /// In the app's own words, never the service's or a sender's.
    pub text: String,
}

impl Problem {
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Problem { kind, text: text.into() }
    }
}

impl From<&str> for Problem {
    fn from(text: &str) -> Self {
        Problem::new(Kind::Refused, text)
    }
}
impl From<String> for Problem {
    fn from(text: String) -> Self {
        Problem::new(Kind::Refused, text)
    }
}
impl From<Problem> for String {
    fn from(problem: Problem) -> Self {
        problem.text
    }
}
impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}
