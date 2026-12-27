//! What a sender of list mail writes about, such as recipes or politics. The window
//! calls these topics. The code doesn't, because in `filing` a topic is a folder to file into.
//!
//! What the person chose for a sender counts most, then the word and website lists here,
//! then what an AI model chose. A theme sorts mail that is already listed somewhere and
//! suggests where to file it. It vouches for nobody, and makes no message deletable.

use crate::accounts::Store;
use crate::ai::themes::ThemeChoices;
use crate::analyze::normalized;
use crate::automated::{is_organization, Senders};
use crate::flags::Flag;
use crate::phishing::{domain_of, Auth, MAILING_SERVICES, PERSONAL_PROVIDERS};
use crate::overview::recall;
use crate::{clean_address, clean_text, DateTime, Mailbox, Message, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(crate) const FILE: &str = "topics.json";
const WHAT: &str = "topics";
const MAX_OWN: usize = 20;
const MAX_NAME: usize = 40;
/// Different subjects that have to be about a theme, because one can mention anything.
const ENOUGH_SUBJECTS: usize = 2;

const RECIPES: &str = "Recipes";
const GROCERIES: &str = "Groceries";
const RESTAURANTS: &str = "Restaurants";
const SHOPPING: &str = "Shopping";
const POLITICAL: &str = "Political";
const NEWS: &str = "News";
const CHARITIES: &str = "Charities";
const TRAVEL: &str = "Travel";
const MONEY: &str = "Money";
const HEALTH: &str = "Health and fitness";
const HOME: &str = "Home and garden";
const PETS: &str = "Pets";
const ENTERTAINMENT: &str = "Entertainment";
const LEARNING: &str = "Learning and jobs";
const TECHNOLOGY: &str = "Technology";
const SOCIAL: &str = "Social networks";

/// The themes the app comes with. Saved by name, so a new name needs the old one kept somewhere.
pub const FIXED: [&str; 16] = [
    RECIPES, GROCERIES, RESTAURANTS, SHOPPING, POLITICAL, NEWS, CHARITIES, TRAVEL, MONEY, HEALTH, HOME, PETS, ENTERTAINMENT, LEARNING, TECHNOLOGY, SOCIAL,
];

/// Well-known senders. A wrong one only sorts mail wrongly. Each led to its company's own
/// page, or had that company's mail records where the page is closed to programs, when it
/// was added (2026-12-27).
const SITES: &[(&str, &[&str])] = &[
    (RECIPES, &[
        "allrecipes.com", "foodnetwork.com", "seriouseats.com", "bonappetit.com", "epicurious.com", "food52.com", "americastestkitchen.com",
        "smittenkitchen.com", "kingarthurbaking.com", "delish.com", "tasty.co", "budgetbytes.com", "thekitchn.com", "simplyrecipes.com", "skinnytaste.com",
    ]),
    (GROCERIES, &[
        "instacart.com", "safeway.com", "kroger.com", "wholefoodsmarket.com", "traderjoes.com", "publix.com", "wegmans.com", "albertsons.com", "aldi.us",
        "sprouts.com", "freshdirect.com", "heb.com", "stopandshop.com", "meijer.com", "thrivemarket.com", "hellofresh.com", "misfitsmarket.com",
    ]),
    (RESTAURANTS, &[
        "doordash.com", "grubhub.com", "opentable.com", "resy.com", "chipotle.com", "starbucks.com", "dominos.com", "panerabread.com", "toasttab.com",
        "seamless.com", "dunkindonuts.com", "chick-fil-a.com",
    ]),
    (SHOPPING, &[
        "amazon.com", "ebay.com", "etsy.com", "target.com", "walmart.com", "costco.com", "bestbuy.com", "macys.com", "nordstrom.com", "kohls.com", "gap.com",
        "oldnavy.com", "llbean.com", "landsend.com", "rei.com", "zappos.com", "qvc.com", "sephora.com", "ulta.com", "nike.com", "jcrew.com", "uniqlo.com",
        "patagonia.com", "samsclub.com",
    ]),
    (POLITICAL, &[
        "actblue.com", "winred.com", "democrats.org", "gop.com", "moveon.org", "dccc.org", "dscc.org", "nrsc.org", "nrcc.org", "indivisible.org", "lwv.org",
        "emilyslist.org", "donaldjtrump.com",
    ]),
    (NEWS, &[
        "nytimes.com", "washingtonpost.com", "wsj.com", "cnn.com", "foxnews.com", "npr.org", "bbc.com", "reuters.com", "apnews.com", "usatoday.com",
        "theguardian.com", "latimes.com", "axios.com", "politico.com", "bloomberg.com", "economist.com", "theatlantic.com", "newyorker.com", "time.com",
        "nbcnews.com", "morningbrew.com", "propublica.org",
    ]),
    (CHARITIES, &[
        "redcross.org", "unicefusa.org", "doctorswithoutborders.org", "salvationarmyusa.org", "habitat.org", "stjude.org", "feedingamerica.org", "wikimedia.org",
        "worldwildlife.org", "nature.org", "aspca.org", "savethechildren.org", "care.org", "oxfamamerica.org", "gofundme.com", "sierraclub.org",
    ]),
    (TRAVEL, &[
        "delta.com", "united.com", "aa.com", "southwest.com", "jetblue.com", "alaskaair.com", "marriott.com", "hilton.com", "hyatt.com", "ihg.com",
        "booking.com", "expedia.com", "hotels.com", "airbnb.com", "vrbo.com", "tripadvisor.com", "kayak.com", "amtrak.com", "hertz.com", "enterprise.com",
        "uber.com", "lyft.com", "priceline.com", "carnival.com", "royalcaribbean.com",
    ]),
    (MONEY, &[
        "chase.com", "bankofamerica.com", "wellsfargo.com", "citi.com", "capitalone.com", "americanexpress.com", "discover.com", "paypal.com", "venmo.com",
        "fidelity.com", "schwab.com", "vanguard.com", "etrade.com", "robinhood.com", "intuit.com", "creditkarma.com", "nerdwallet.com", "usbank.com",
        "sofi.com", "experian.com",
    ]),
    (HEALTH, &[
        "fitbit.com", "onepeloton.com", "strava.com", "myfitnesspal.com", "weightwatchers.com", "planetfitness.com", "webmd.com", "healthline.com",
        "mayoclinic.org", "noom.com", "cvs.com", "walgreens.com",
    ]),
    (HOME, &[
        "homedepot.com", "lowes.com", "wayfair.com", "ikea.com", "crateandbarrel.com", "westelm.com", "potterybarn.com", "williams-sonoma.com",
        "acehardware.com", "burpee.com", "zillow.com", "redfin.com", "houzz.com", "overstock.com",
    ]),
    (PETS, &["chewy.com", "petco.com", "petsmart.com", "barkbox.com", "rover.com", "petfinder.com", "akc.org"]),
    (ENTERTAINMENT, &[
        "netflix.com", "hulu.com", "disneyplus.com", "spotify.com", "ticketmaster.com", "livenation.com", "stubhub.com", "fandango.com", "amctheatres.com",
        "steampowered.com", "nintendo.com", "playstation.com", "xbox.com", "goodreads.com", "audible.com", "roku.com", "epicgames.com", "youtube.com",
    ]),
    (LEARNING, &[
        "coursera.org", "udemy.com", "edx.org", "khanacademy.org", "duolingo.com", "indeed.com", "glassdoor.com", "ziprecruiter.com", "monster.com",
        "skillshare.com", "masterclass.com", "ted.com",
    ]),
    (TECHNOLOGY, &[
        "github.com", "microsoft.com", "adobe.com", "dropbox.com", "zoom.us", "slack.com", "atlassian.com", "wired.com", "arstechnica.com", "techcrunch.com",
        "logitech.com", "samsung.com", "dell.com", "hp.com",
    ]),
    (SOCIAL, &[
        "facebook.com", "facebookmail.com", "instagram.com", "linkedin.com", "x.com", "twitter.com", "pinterest.com", "reddit.com", "nextdoor.com",
        "tiktok.com", "snapchat.com", "discord.com", "bsky.app",
    ]),
];

/// Words as `normalized` writes them: some that tell only in a sender's name, then some
/// that tell there and in a subject.
type Words = (&'static str, &'static [&'static str], &'static [&'static str]);
const WORDS: &[Words] = &[
    (RECIPES, &["kitchen", "cooks"], &[
        "recipe", "recipes", "cookbook", "cookbooks", "cooking", "baking", "weeknight dinner", "weeknight dinners", "slow cooker", "instant pot", "air fryer",
        "sheet pan", "casserole", "casseroles", "soup", "soups", "sourdough", "meal prep", "cookies", "cake",
    ]),
    (GROCERIES, &["foods", "market basket", "food co op"], &[
        "grocery", "groceries", "supermarket", "supermarkets", "weekly ad", "fresh produce", "meal kit", "meal kits", "farmers market", "digital coupons",
    ]),
    (RESTAURANTS, &["cafe", "bistro", "grill", "diner", "pizzeria"], &[
        "restaurant", "restaurants", "takeout", "pizza", "burger", "burgers", "burrito", "burritos", "happy hour", "our menu", "new menu", "free appetizer", "dine in",
    ]),
    (POLITICAL, &["pac", "dnc", "rnc"], &[
        "politics", "congress", "senate", "senator", "congressman", "congresswoman", "for governor", "for president", "for mayor", "democrat", "democrats",
        "democratic party", "republican", "republicans", "gop", "ballot", "midterm", "midterms", "election", "elections", "voters", "voter registration",
        "polling place", "petition", "fec deadline", "grassroots", "filibuster",
    ]),
    (NEWS, &["news", "times", "herald", "tribune", "gazette", "chronicle", "newspaper", "daily news"], &[
        "breaking news", "morning briefing", "evening briefing", "top stories", "headlines", "today s news", "the week in",
    ]),
    (CHARITIES, &["foundation", "charity", "charities", "relief", "rescue mission"], &[
        "nonprofit", "matching gift", "your gift", "donate", "donation", "donations", "tax deductible", "giving tuesday", "food bank", "volunteer", "volunteers",
        "fundraiser",
    ]),
    (TRAVEL, &["airlines", "airways", "tours"], &[
        "travel", "flight", "flights", "airfare", "hotel", "hotels", "cruise", "cruises", "getaway", "getaways", "vacation", "vacations", "resort", "resorts",
        "road trip", "all inclusive",
    ]),
    (MONEY, &["bank", "credit union", "financial", "investments"], &[
        "credit score", "investing", "investors", "stock market", "stocks", "interest rate", "interest rates", "mortgage rates", "savings account", "retirement",
        "401 k", "portfolio", "personal finance", "dividend", "dividends", "crypto", "bitcoin", "cash back",
    ]),
    (HEALTH, &["wellness", "health"], &[
        "fitness", "workout", "workouts", "yoga", "pilates", "gym", "vitamins", "supplements", "nutrition", "weight loss", "steps", "meditation", "marathon",
    ]),
    (HOME, &["furniture", "hardware", "nursery", "realty"], &[
        "garden", "gardens", "gardening", "gardeners", "home decor", "home improvement", "decor", "mattress", "mattresses", "rugs", "perennials", "pruning",
        "seed swap", "seeds", "patio", "bedding", "lawn", "diy", "open houses", "real estate", "homes for sale",
    ]),
    (PETS, &["paws", "pawprint", "veterinary"], &[
        "pet", "pets", "dog", "dogs", "cat", "cats", "puppy", "puppies", "kitten", "kittens", "kibble", "pet food", "litter",
    ]),
    (ENTERTAINMENT, &["books", "bookstore", "museum", "theater", "theatre", "cinema", "records", "games"], &[
        "movie", "movies", "concert", "concerts", "now streaming", "season finale", "new episode", "new episodes", "video game", "video games", "podcast",
        "box office", "playlist", "in paperback", "novels", "on tour",
    ]),
    (LEARNING, &["university", "college", "academy", "institute", "careers"], &[
        "course", "courses", "webinar", "webinars", "job alert", "job alerts", "new jobs", "jobs for you", "hiring", "career", "resume", "tutorial", "tutorials",
        "lesson", "lessons", "scholarship",
    ]),
    (TECHNOLOGY, &["tech", "technology", "technologies"], &[
        "software", "developer", "developers", "release notes", "changelog", "open source", "cybersecurity", "laptop", "laptops", "smartphone", "smartphones",
        "gadget", "gadgets", "javascript", "python", "linux", "artificial intelligence",
    ]),
    (SOCIAL, &[], &[
        "friend request", "friend requests", "new follower", "new followers", "commented on", "mentioned you", "tagged you", "connection request", "liked your",
        "people you may know", "new connections",
    ]),
];
/// Shops of every kind write like this, so it counts only if nothing else does.
const SELLING: Words = (SHOPPING, &["outlet", "boutique", "shoes", "jewelry", "clothing", "apparel", "deals"], &[
    "sale", "sales", "clearance", "free shipping", "new arrivals", "back in stock", "sitewide", "doorbusters", "gift guide", "promo code", "bestsellers", "best sellers",
    "your cart", "off everything", "shop now", "deal", "deals", "outfits", "20 off", "25 off", "30 off", "40 off", "50 off", "60 off", "70 off",
]);

/// Sites that send mail for many others, beside those in `phishing`. What one sender there
/// writes about says nothing about the next.
const SHARED: &[&str] = &["shopifyemail.com", "ccsend.com", "ghost.io", "medium.com", "patreon.com", "meetup.com", "eventbrite.com", "evite.com"];

/// The website that a filter could name instead of this address, if all mail from there
/// is one organization's.
pub(crate) fn own_site(email: &str) -> Option<&str> {
    domain_of(email).filter(|site| ![PERSONAL_PROVIDERS, MAILING_SERVICES, SHARED].iter().any(|shared| shared.contains(site)))
}

/// What a message's sender writes about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Theme {
    pub name: String,
    /// An AI model chose it, not the person or the app's own lists.
    pub by_ai: bool,
}

/// What the person said about themes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Themes {
    /// Beside the ones the app comes with.
    pub own: BTreeSet<String>,
    /// By the sender's address. None: it has no theme, whatever anything else says.
    pub senders: BTreeMap<String, Option<String>>,
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Themes {
    /// Every theme there is, with hers last.
    pub fn names(&self) -> Vec<String> {
        FIXED.iter().map(|name| name.to_string()).chain(self.own.iter().cloned()).collect()
    }

    fn has(&self, name: &str) -> bool {
        FIXED.contains(&name) || self.own.contains(name)
    }

    /// Drops whatever isn't in the form the app itself writes.
    pub(crate) fn checked(mut self) -> Self {
        self.own.retain(|name| clean_name(name).as_ref() == Ok(name));
        self.own = std::mem::take(&mut self.own).into_iter().take(MAX_OWN).collect();
        let own = &self.own;
        self.senders.retain(|email, theme| {
            !email.is_empty() && clean_address(email) == *email && theme.as_deref().is_none_or(|name| FIXED.contains(&name) || own.contains(name))
        });
        self
    }
}

/// A name for a theme of hers, or what to tell her about it.
fn clean_name(typed: &str) -> Result<String, String> {
    let name = clean_text(typed, MAX_NAME).trim().to_string();
    if normalized(&name).trim().is_empty() {
        return Err("Give the topic a name.".into());
    }
    match FIXED.iter().find(|fixed| same(fixed, &name)) {
        Some(fixed) => Err(format!("There is already a topic called \"{fixed}\".")),
        None => Ok(name),
    }
}

fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(&format!(" {w} ")))
}

/// The one with the most, or None if there are too few or two have as many.
fn clearest(counts: impl Iterator<Item = (&'static str, usize)>, enough: usize) -> Option<&'static str> {
    let mut counts: Vec<_> = counts.filter(|(_, n)| *n >= enough).collect();
    counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    match counts[..] {
        [(_, first), (_, second), ..] if first == second => None,
        [(theme, _), ..] => Some(theme),
        [] => None,
    }
}

/// What the lists above say about one sender's mail. The name counts most: a newspaper's
/// recipes come from the newspaper's site.
fn by_lists(email: &str, mail: &[&Message]) -> Option<&'static str> {
    let names: Vec<String> = mail.iter().map(|m| normalized(&m.from_name)).collect();
    let named = |&(theme, in_name, anywhere): &Words| (theme, names.iter().filter(|name| has(name, in_name) || has(name, anywhere)).count());
    let subjects: BTreeSet<String> = mail.iter().map(|m| normalized(&m.subject)).collect();
    let about = |&(theme, _, anywhere): &Words| (theme, subjects.iter().filter(|subject| has(subject, anywhere)).count());
    // Of one sender's many names, most have to say so.
    let most = names.len() / 2 + 1;
    let site = || domain_of(email).and_then(|site| SITES.iter().find(|(_, sites)| sites.contains(&site))).map(|(theme, _)| *theme);
    clearest(WORDS.iter().map(named), most)
        .or_else(site)
        .or_else(|| clearest(WORDS.iter().map(about), ENOUGH_SUBJECTS))
        // Two that are as likely are left to the person or a model, not called shopping.
        .or_else(|| {
            let undecided = WORDS.iter().map(about).any(|(_, n)| n >= ENOUGH_SUBJECTS);
            clearest([named(&SELLING)].into_iter(), most).or_else(|| clearest([about(&SELLING)].into_iter(), ENOUGH_SUBJECTS)).filter(|_| !undecided)
        })
}

/// Mail that can show what its sender writes about.
fn is_plain(m: &Message) -> bool {
    m.auth == Auth::Pass && !m.spam && !m.from_email.is_empty() && !m.hidden_text && !m.flag.as_ref().is_some_and(Flag::is_unwanted)
}

/// Senders whose mail goes to many people, with that mail. A person isn't one, even if
/// they write often.
fn listing(mailbox: &Mailbox) -> HashMap<&str, Vec<&Message>> {
    let (people, messages): (_, Vec<&Message>) = (&mailbox.people, mailbox.messages.iter().filter(|m| !m.spam).collect());
    let senders = Senders::new(&messages);
    let mut by_sender: HashMap<&str, Vec<&Message>> = HashMap::new();
    for m in messages.into_iter().filter(|m| is_plain(m)) {
        by_sender.entry(&m.from_email).or_default().push(m);
    }
    by_sender.retain(|email, mail| {
        let person = people.know(email) && !is_organization(email);
        !person && !people.own.contains(*email) && !people.flagged.contains_key(*email) && mail.iter().filter(|m| senders.automated(m)).count() * 2 > mail.len()
    });
    by_sender
}

/// Fills in each message's theme. One that stands out from its sender's list mail gets
/// none, because it is more likely a receipt or an answer.
pub(crate) fn fill(mailbox: &mut Mailbox, said: &Themes, by_ai: &ThemeChoices) {
    let found: HashMap<String, Theme> = listing(mailbox).into_iter().filter_map(|(email, mail)| {
        let theme = match said.senders.get(email) {
            Some(theme) => (theme.clone()?, false),
            None => match by_lists(email, &mail) {
                Some(theme) => (theme.to_string(), false),
                None => (by_ai.get(email)?.clone(), true),
            },
        };
        // One of hers may be gone since.
        let (name, by_ai) = Some(theme).filter(|(name, _)| said.has(name))?;
        Some((email.to_string(), Theme { name, by_ai }))
    }).collect();
    let messages: Vec<&Message> = mailbox.messages.iter().filter(|m| !m.spam).collect();
    let senders = Senders::new(&messages);
    let themes: Vec<Option<Theme>> = mailbox.messages.iter().map(|m| found.get(&m.from_email).filter(|_| is_plain(m) && senders.automated(m)).cloned()).collect();
    for (m, theme) in mailbox.messages.iter_mut().zip(themes) {
        m.theme = theme;
    }
}

/// The same by the app's own lists alone, for the phone app.
pub fn fill_by_lists(mailbox: &mut Mailbox) {
    fill(mailbox, &Themes::default(), &ThemeChoices::new());
}

/// Senders that nothing has a theme for yet, and that the person didn't say has none, for a model to look at.
pub(crate) fn unsorted<'a>(mailbox: &'a Mailbox, said: &Themes) -> BTreeSet<&'a str> {
    listing(mailbox).into_iter().filter(|(email, mail)| !said.senders.contains_key(*email) && mail.iter().all(|m| m.theme.is_none())).map(|(email, _)| email).collect()
}

/// What the lists here say about every sender that they know, to compare a model with.
pub(crate) fn sorted_by_lists(mailbox: &Mailbox) -> BTreeMap<&str, &'static str> {
    listing(mailbox).into_iter().filter_map(|(email, mail)| Some((email, by_lists(email, &mail)?))).collect()
}

/// How well mail was sorted. Only counts, so they are safe to share.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    /// Senders whose mail goes to many people.
    pub senders: usize,
    /// Of those, with a theme that she or the app's own lists gave.
    pub sorted: usize,
    /// With one that a model chose.
    pub by_ai: usize,
}

/// By the saved results of the last check, for all accounts together.
pub fn share(store: &Store, now: DateTime<Utc>) -> Result<Share, String> {
    let mut all = Share::default();
    for (_, mailbox) in recall(store, now)?.map(|(_, accounts)| accounts).unwrap_or_default().iter().filter_map(|a| a.saved.as_ref()) {
        for mail in listing(mailbox).values() {
            all.senders += 1;
            match mail.iter().find_map(|m| m.theme.as_ref()) {
                Some(Theme { by_ai: true, .. }) => all.by_ai += 1,
                Some(_) => all.sorted += 1,
                None => {}
            }
        }
    }
    Ok(all)
}

impl Store {
    pub fn themes(&self) -> Result<Themes, String> {
        self.saved(FILE, WHAT)
    }

    /// `theme` is None to let the app decide again, and `Some(None)` for no theme at all.
    pub fn set_theme(&self, email: &str, theme: Option<Option<String>>) -> Result<(), String> {
        if email.is_empty() || clean_address(email) != email {
            return Err("That sender's address can't be used.".into());
        }
        let mut known = true;
        self.change_saved(FILE, WHAT, |all: &mut Themes| match theme {
            None => {
                all.senders.remove(email);
            }
            Some(theme) => {
                known = theme.as_deref().is_none_or(|name| all.has(name));
                if known {
                    all.senders.insert(email.to_string(), theme);
                }
            }
        })?;
        known.then_some(()).ok_or_else(|| "That topic doesn't exist any more.".into())
    }

    /// Returns the name as it was saved.
    pub fn add_theme(&self, typed: &str) -> Result<String, String> {
        let name = clean_name(typed)?;
        let mut refused = None;
        self.change_saved(FILE, WHAT, |all: &mut Themes| {
            if let Some(there) = all.own.iter().find(|own| same(own, &name)) {
                refused = Some(format!("There is already a topic called \"{there}\"."));
            } else if all.own.len() >= MAX_OWN {
                refused = Some(format!("You can have up to {MAX_OWN} topics of your own. Remove one first."));
            } else {
                all.own.insert(name.clone());
            }
        })?;
        refused.map_or(Ok(name), Err)
    }

    /// Only one of hers. Its senders are sorted by the app again.
    pub fn remove_theme(&self, name: &str) -> Result<(), String> {
        if let Some(rule) = self.custom_rules()?.iter().find(|r| r.themes.iter().any(|t| t == name)) {
            return Err(format!("Your rule \"{}\" uses this topic. Change the rule first.", rule.name));
        }
        self.change_saved(FILE, WHAT, |all: &mut Themes| {
            if all.own.remove(name) {
                all.senders.retain(|_, theme| theme.as_deref() != Some(name));
            }
        })
    }

    /// Adds the themes from another computer. What she chose here counts for more.
    pub(crate) fn add_themes(&self, others: Themes) -> Result<(), String> {
        self.change_saved(FILE, WHAT, |all: &mut Themes| {
            for name in others.own {
                if all.own.len() < MAX_OWN && !all.own.iter().any(|own| same(own, &name)) {
                    all.own.insert(name);
                }
            }
            for (email, theme) in others.senders {
                if theme.as_deref().is_none_or(|name| all.has(name)) {
                    all.senders.entry(email).or_insert(theme);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::TempStore;
    use crate::analyze::tests::now;
    use crate::custom_rules::{CustomRule, RuleList};
    use crate::People;
    use chrono::Duration;

    fn mail(name: &str, email: &str, subjects: &[&str]) -> Vec<Message> {
        subjects.iter().enumerate().map(|(i, subject)| Message {
            id: format!("{email}-{i}"), from_name: name.into(), from_email: email.into(), subject: subject.to_string(),
            received_at: now() - Duration::days(i as i64), bulk: true, auth: Auth::Pass, ..Default::default()
        }).collect()
    }
    fn theme_with(mut mailbox: Mailbox, said: &Themes, by_ai: &[(&str, &str)]) -> Option<(String, bool)> {
        let by_ai = by_ai.iter().map(|(email, theme)| (email.to_string(), theme.to_string())).collect();
        fill(&mut mailbox, said, &by_ai);
        let first = mailbox.messages[0].theme.clone();
        assert!(mailbox.messages.iter().all(|m| m.theme == first || !is_plain(m)), "a sender has one theme");
        first.map(|t| (t.name, t.by_ai))
    }
    fn theme_of(messages: Vec<Message>) -> Option<String> {
        theme_with(Mailbox { messages, ..Default::default() }, &Themes::default(), &[]).map(|(name, _)| name)
    }

    #[test]
    fn the_lists_are_in_the_form_they_are_compared_in() {
        for (theme, in_name, anywhere) in WORDS.iter().chain([&SELLING]) {
            assert!(FIXED.contains(theme));
            for word in in_name.iter().chain(*anywhere) {
                assert_eq!(normalized(word).trim(), *word);
            }
        }
        let mut seen = BTreeSet::new();
        for (theme, sites) in SITES {
            assert!(FIXED.contains(theme));
            for site in *sites {
                assert_eq!(domain_of(&format!("news@mail.{site}")), Some(*site));
                assert!(seen.insert(site), "{site} is listed twice");
            }
        }
    }

    #[test]
    fn a_sender_is_sorted_by_name_then_site_then_subjects() {
        for (name, email, subjects, expected) in [
            ("Meadow Kitchen Recipes", "weekly@meadow.example", &["This week"][..], Some(RECIPES)),
            ("Fresh Aisle Groceries", "ads@aisle.example", &["Big sale", "Final sale"], Some(GROCERIES)),
            ("Ann Lee for Congress", "team@annlee.example", &["Tonight"], Some(POLITICAL)),
            ("Amazon", "deals@marketing.amazon.com", &["For you"], Some(SHOPPING)),
            ("The New York Times Cooking", "nytdirect@nytimes.com", &["Tonight"], Some(NEWS)),
            ("NYT Cooking", "nytdirect@nytimes.com", &["Tonight"], Some(RECIPES)),
            ("NYT", "nytdirect@nytimes.com", &["The Senate votes", "What the Senate did"], Some(NEWS)),
            ("Harbor Lane", "hello@harbor.example", &["New arrivals", "Extra 20% off"], Some(SHOPPING)),
            ("Joy", "hello@joy.example", &["Five soups", "The best sourdough", "Our sale"], Some(RECIPES)),
            ("Joy", "hello@joy.example", &["Five soups", "News from Joy"], None),
            ("Joy", "hello@joy.example", &["Five soups", "Five soups"], None),
            ("Joy", "hello@joy.example", &["Five soups", "A cake", "Your dog", "Your cat", "A sale", "Another sale"], None),
            ("Joy", "hello@joy.example", &["Hello", "Good morning"], None),
        ] {
            assert_eq!(theme_of(mail(name, email, subjects)).as_deref(), expected, "{name} {email} {subjects:?}");
        }
    }

    #[test]
    fn only_confirmed_mail_to_many_people_is_sorted() {
        let recipes = || mail("Meadow Recipes", "weekly@meadow.example", &["One", "Two", "Three"]);
        let changed = |change: fn(&mut Message)| {
            let mut all = recipes();
            all.iter_mut().for_each(change);
            theme_of(all)
        };
        assert!(changed(|_| ()).is_some());
        assert_eq!(changed(|m| m.auth = Auth::Missing), None);
        assert_eq!(changed(|m| m.spam = true), None);
        assert_eq!(changed(|m| m.hidden_text = true), None);
        assert_eq!(changed(|m| m.flag = Some(Flag::Spam)), None);
        assert_eq!(theme_of(mail("Ann's Recipes", "ann@gmail.com", &["One"]).into_iter().map(|m| Message { bulk: false, ..m }).collect()), None, "a person");

        let known = |email: &str| {
            let people = People { contacts: [email.to_string()].into(), ..Default::default() };
            theme_with(Mailbox { messages: mail("Meadow Recipes", email, &["One"]), people, ..Default::default() }, &Themes::default(), &[])
        };
        assert_eq!(known("ann@meadow.example"), None, "a friend who writes through a list");
        assert!(known("newsletter@meadow.example").is_some(), "an organization in her contacts");
    }

    #[test]
    fn her_choice_counts_most_and_the_models_least() {
        const LETTER: &str = "weekly@meadow.example";
        let named = || Mailbox { messages: mail("Meadow Recipes", LETTER, &["One"]), ..Default::default() };
        let vague = || Mailbox { messages: mail("Meadow", LETTER, &["One"]), ..Default::default() };
        let said = |theme: Option<&str>| Themes { own: ["Porsche".to_string()].into(), senders: [(LETTER.to_string(), theme.map(String::from))].into() };
        let by_ai = &[(LETTER, PETS)][..];
        assert_eq!(theme_with(named(), &Themes::default(), by_ai), Some((RECIPES.into(), false)));
        assert_eq!(theme_with(vague(), &Themes::default(), by_ai), Some((PETS.into(), true)));
        assert_eq!(theme_with(named(), &said(Some("Porsche")), by_ai), Some(("Porsche".into(), false)));
        assert_eq!(theme_with(named(), &said(None), by_ai), None, "she said it has none");
        assert_eq!(theme_with(vague(), &Themes::default(), &[(LETTER, "Porsche")]), None, "a theme that is gone");
        assert_eq!(unsorted(&vague(), &Themes::default()), [LETTER].into());
        assert!(unsorted(&vague(), &said(None)).is_empty());
    }

    #[test]
    fn themes_of_her_own_are_tidied_kept_apart_and_removed_with_their_senders() {
        let store = TempStore::new("themes");
        assert_eq!(store.add_theme("  Porsche\u{202e} ").unwrap(), "Porsche");
        for wrong in ["", "  ", "!", "recipes", "porsche"] {
            assert!(store.add_theme(wrong).is_err(), "{wrong:?}");
        }
        store.set_theme("news@club.example", Some(Some("Porsche".into()))).unwrap();
        store.set_theme("news@other.example", Some(None)).unwrap();
        assert!(store.set_theme("news@club.example", Some(Some("Boats".into()))).is_err());
        assert!(store.set_theme("not an address", None).is_err());

        let rule = CustomRule { name: "Cars".into(), themes: vec!["Porsche".into()], list: RuleList::Ads, ..Default::default() };
        store.save_rule(rule, None).unwrap();
        assert!(store.remove_theme("Porsche").unwrap_err().contains("Cars"));
        store.remove_rule("Cars").unwrap();
        store.remove_theme("Porsche").unwrap();
        assert_eq!(store.themes().unwrap(), Themes { own: BTreeSet::new(), senders: [("news@other.example".to_string(), None)].into() });
        store.set_theme("news@other.example", None).unwrap();
        assert_eq!(store.themes().unwrap(), Themes::default());
        for i in 0..MAX_OWN {
            store.add_theme(&format!("Topic {i}")).unwrap();
        }
        assert!(store.add_theme("One more").is_err());
    }

    #[test]
    fn themes_from_another_computer_are_checked_and_hers_here_count_for_more() {
        let store = TempStore::new("themes-setup");
        store.add_theme("Boats").unwrap();
        store.set_theme("a@a.example", Some(Some("Boats".into()))).unwrap();
        let senders = [("a@a.example", Some("Pets")), ("b@b.example", Some("Cars")), ("c@c.example", Some("Made up")), ("not an address", None)];
        let others = Themes { own: ["Cars", "boats", "Pets", "\u{202e}x"].map(String::from).into(), senders: senders.map(|(e, t)| (e.to_string(), t.map(String::from))).into() };
        store.add_themes(others.checked()).unwrap();
        let all = store.themes().unwrap();
        assert_eq!(all.own, ["Boats", "Cars"].map(String::from).into());
        assert_eq!(all.senders, [("a@a.example", "Boats"), ("b@b.example", "Cars")].map(|(e, t)| (e.to_string(), Some(t.to_string()))).into());
    }

    #[test]
    fn a_shared_site_belongs_to_nobody() {
        assert_eq!(own_site("deals@marketing.shop.example"), Some("shop.example"));
        for shared in ["ann@gmail.com", "letter@substack.com", "shop@mail.mailchimp.com", "store@shopifyemail.com"] {
            assert_eq!(own_site(shared), None, "{shared}");
        }
    }
}
