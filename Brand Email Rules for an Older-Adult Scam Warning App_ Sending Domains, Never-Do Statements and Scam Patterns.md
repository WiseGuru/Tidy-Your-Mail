# Brand Email Rules for an Older-Adult Scam Warning App: Sending Domains, Never-Do Statements and Scam Patterns (Priority 1 and 2)

You cannot get a complete, official list of sending domains for most of these brands from public sources. Only McAfee, Norton/LifeLock and DHL publish real lists. For Google, Microsoft, Amazon, UPS and Chase, official pages name only one or two domains. For Walmart, Citi, Capital One and Bank of America customer mail, the only evidence is from third parties. Apple, Best Buy/Geek Squad and Medicare are "not found". Because of this, the app's main rule should be "brand claim + DMARC-aligned pass on a known root domain = genuine". The allow-list should be treated as a set you keep adding to over time, not as a list you can finish.

## TL;DR
- **Completeness is not achievable from public sources.** McAfee (18 addresses on 6 registrable domains, several of them shared Adobe infrastructure), Norton (30 domains, 7 of them third-party vendors) and DHL publish lists. Every other Priority 1/2 brand publishes only partial lists or none. Expect false alarms on genuine mail from domains no one has documented, and give users a "this is real" override.
- **Passing SPF/DKIM/DMARC does not prove a message is safe.** Scammers have sent mail that passes every check from Google's real no-reply@accounts.google.com, with links to sites.google.com. Real-platform abuse (Google Sites, calendar invites, shared Adobe/AWS sending services) has to be caught by link and content rules, not sender rules.
- **The strongest code-checkable signs** are: the brand in the display name or body with a free-mail or non-brand sender domain; a phone number to call in a "renewal/invoice" message (McAfee says it never requires this); and requests for gift cards or passwords. Urgency, generic greetings and misspellings are weak signs, and no source gave a measured false-positive rate.

## 1. Summary

**Top 10 findings for writing rules**
1. **McAfee publishes an exact sender list** that includes non-McAfee shared domains (adobe-campaign.com, email-ssl.com, campaign.adobe.com).\[1\] Match those by exact address plus DKIM pass, never by domain.
2. **Norton's official list (modified 11/02/2026)** includes trustpilot.com, onetrust.com, cleverbridge.com and other vendor domains.\[2\] Allow-listing these whole domains would let any Trustpilot or Cleverbridge customer's mail through as "Norton".
3. **DHL** says official mail comes from @dhl.com and subdomains, @dpdhl.com, @dhl-news.com and country domains such as @dhl.de, and that it never uses free-mail.\[3\]\[4\]
4. **UPS** says it sends from "ups.com and upsemail.com" (UPS Vietnam/Colombia pages). Its US page says epackage links "will always start with https://ftp2.ups.com." \[5\]\[6\]
5. **Google** says that in genuine mail the From and Return-Path both contain "@google.com". Kaspersky documented phishing that passed DKIM as accounts.google.com, so "google.com + pass" still needs a link check (sites.google.com is a red flag in "support/subpoena" mail).\[7\]\[8\]
6. **Microsoft** officially names one sender for account security, account-security-noreply@accountprotection.microsoft.com.\[9\] No full Microsoft list was found.
7. **Amazon** country pages say mail comes from the local Amazon domain (amazon.com, amazon.in, amazonpay.in, amazon.com.au, amazon.com.be, amazon.fr).\[10\]\[11\]\[12\] The US page blocked automated access.
8. **Chase**: the only first-party statement is an official @ChaseSupport post (2021) naming chase@fraudalert.chase.com.\[13\] Capital One's sending domains come only from Sublime Security's MIT-licensed rule, which also excludes shared vendors (olbanking.com, bynder.com, gcs-web.com).\[14\]\[15\]
9. **Older adults reported $7.748B in losses to IC3 in 2025** (201,266 complaints). Investment fraud ($3.52B) and tech/customer support scams ($1.04B) lead.\[16\]\[17\] FTC data puts government and business impersonation second and third by dollars for older adults.\[18\]\[19\]
10. **Display-name checks need word boundaries and exceptions**: "UPS" sits inside "groups"/"updates", "Citi" inside "Citizens", "Medicare" appears in genuine Medicare Advantage insurer mail, and "Norton" and "Chase" are common names.

**Biggest gaps**
- No official sender list found for Walmart, Citi, Capital One, Bank of America (customer mail), Apple, Best Buy/Geek Squad or Medicare.
- No live DNS lookups were possible in this research. All DMARC policies below are unverified third-party claims.
- SpamAssassin/KAM and Rspamd rules were not reviewed. No public, maintained, licensed list of brand sending domains was found.
- Priority 3 was not reached (see section 8).

## 2. Table 1: Sending domains

DMARC: I could not do live DNS lookups. Third-party sites claim p=reject for capitalone.com (orbiplot.com), microsoft.com and accountprotection.microsoft.com (emailvalidation.io), and chase.com and fraudalert.chase.com (safebrowz.com).\[20\] None of these are official. Verify by DNS before relying on them.

| organization | domain | used for | shared with others? | evidence | link | date |
|---|---|---|---|---|---|---|
| McAfee | mcafee.com (subdomains: authentication., authenticate., communication., mailing., notification., protect., smmktg., smtx., mail.idtheftprotection.; addresses consumersupport@, donotreply@, no_reply@, research@) | logins/passcodes, product news, downloads, support, ID protection | no | official (page body read via search snippet; full fetch truncated in navigation) | https://www.mcafee.com/en-us/cyber-scam/customer-scam-awareness.html | undated\[1\] |
| McAfee | mcafeemobilesecurity.com (no-reply@) | mobile app mail | no | official | same | undated\[1\] |
| McAfee | adobe-campaign.com (only mcafeeinc-mkt-prod2@adobe-campaign.com) | marketing | yes | official | same | undated\[1\] |
| McAfee | adobe.com (only info@protect.mcafee.com.cname.campaign.adobe.com, as printed) | marketing | yes | official | same | undated\[1\] |
| McAfee | email-ssl.com (only mcafee@mail.email-ssl.com) | marketing | yes (treat as shared; owner not confirmed) | official | same | undated\[1\] |
| Norton/LifeLock | norton.com (identity., login., secure., lifelock., mylogin., myidentity., family., mail., mails., email., emails., e-mail., identityprotection., subscriptions.) | account, ID protection, marketing, subscriptions | no | official | https://support.norton.com/sp/en/us/home/current/solutions/v71088498 | 2026-11-02\[2\] |
| Norton/LifeLock | nortonlifelock.com, securenorton.com, lifelock.com | account and product mail | no | official | same | 2026-11-02\[2\] |
| Norton/LifeLock | nortonstore.hk, nortonstore.cn, nortonstore.tw, nortonstore.kr, nortonstore.jp (mail. subdomain) | regional store mail | no | official | same | 2026-11-02\[2\] |
| Norton/LifeLock | zuberance.com, ifeelgoods.com, trustpilot.com, club-off.com, onetrust.com (m.), cleverbridge.com, creditview.co.uk | reviews, rewards, consent, billing, credit (vendors) | yes | official | same | 2026-11-02\[2\] |
| DHL | dhl.com (e.g. del.dhl.com, express.dhl.com) | shipment and company mail | no | official | https://www.dhl.com/gb-en/home/footer/fraud-awareness.html | undated\[4\] |
| DHL | dpdhl.com, dhl-news.com | group and news mail | no | official | same | undated\[4\] |
| DHL | dhlecommerce.co.uk (ship.) | UK eCommerce | no | official | same | undated\[4\] |
| DHL | dhl.de, dhl.fr, dhl.ae (page says "country domains after @dhl"; other countries not listed) | country mail | no | official | same | undated\[4\] |
| UPS | ups.com | notifications | no | official (UPS Vietnam/Colombia pages, seen as search snippets) | https://www.ups.com/vi/en/support/shipping-support/legal-terms-conditions/learn-to-recognize-fraud | undated\[5\] |
| UPS | upsemail.com | notifications/marketing | no | official (same) | same | undated\[5\] |
| Microsoft | microsoft.com (accountprotection.microsoft.com, account-security-noreply@) | account security alerts and codes | no | official | https://support.microsoft.com/en-us/account-billing/what-happens-if-there-s-an-unusual-sign-in-to-your-account-eba43e04-d348-b914-1e95-fb5052d3d8f0 | undated\[9\] |
| Google | google.com (From and Return-Path) | Ads/AdSense and general Google mail | no (but Google's own services let any user trigger mail; see Table 3) | official | https://support.google.com/adsense/answer/12062038?hl=en | undated\[8\] |
| Google | google.com (googlepay-noreply@google.com) | Google Pay verification | no | official | https://support.google.com/pay/send/answer/6285511 | undated\[21\] |
| Google | accounts.google.com (no-reply@) | security alerts | no | secondary (Kaspersky) | https://www.kaspersky.com/blog/dkim-replay-attack-through-google-oauth/53392/ | 2025\[7\] |
| Amazon | amazon.com, amazon.in, amazonpay.in | orders, account | no | official (Amazon India help page) | https://www.amazon.in/gp/help/customer/display.html?nodeId=T2lyJhZQjQhnJlWdJ3 | undated\[12\] |
| Amazon | amazon.com.au | orders, account | no | official | https://www.amazon.com.au/gp/help/customer/display.html?nodeId=G4YFYCCNUSENA23B | undated\[10\] |
| Amazon | amazon.com.be, amazon.fr | orders, account | no | official | https://www.amazon.com.be/-/en/gp/help/customer/display.html/ref=hp_gt_pt_idamznemail_be/?nodeId=G4YFYCCNUSENA23B | undated\[11\] |
| Chase | chase.com (chase@fraudalert.chase.com) | fraud alerts | no | official (@ChaseSupport on X) | https://x.com/ChaseSupport/status/1399692978030010369 | 2021-06\[13\] |
| Bank of America | bofa.com | recruiting mail only | no | official | https://careers.bankofamerica.com/en-us/job-recruitment-scams | undated\[22\] |
| Bank of America | bankofamerica.com (emcom., bounce.emcom., ealerts.) | service/marketing mail | no | secondary (header analysis, onlinethreatalerts.com) | https://www.onlinethreatalerts.com/article/2018/4/25/beware-of-bank-of-america-contact-us-as-soon-as-possible-to-update-your-personal-information-scam/ | 2018-04-25\[23\] |
| Citi | citi.com (info6.citi.com, e.g. alerts@, CitibankService@) | alerts, retail banking | no | secondary (header record, spam.org) | https://www.spam.org/complaint?uid=C-CITI-COM-5SZTKFD1L5 | 2024-08-13 (message date)\[24\] |
| Capital One | capitalone.com, capitalone.co.uk, capitaloneshopping.com, capitalonesoftware.com, capitalonebooking.com, capitalonetravel.com | bank, shopping, travel | no | secondary (Sublime rule allow-list) | https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/ | undated\[15\] |
| Capital One | olbanking.com (Fiserv), bynder.com, gcs-web.com | online banking platform, assets, investor relations | yes | secondary (same) | same | undated\[15\] |
| Capital One | capitalonearena.com | arena (not bank mail) | no | secondary (same) | same | undated\[15\] |
| Walmart | walmart.com (surveysupport@walmart.com mentioned) | orders, surveys | no | secondary (Norton LifeLock) | https://lifelock.norton.com/learn/fraud/walmart-scams | undated\[25\] |
| Apple | apple.com, id.apple.com (appleid@), itunes.com | account, purchases | no | inferred (Apple Community forum quoting an older Apple page; not on JSON) | https://discussions.apple.com/thread/255327419 | undated\[26\] |

Other genuine link destinations documented: Google security pages at support.google.com and myaccount.google.com (Kaspersky, guard.io);\[7\]\[27\] Amazon "something".amazon.<country> and pay.amazon.<country> (Amazon Belgium page);\[11\] UPS ftp2.ups.com (UPS US fight-fraud page, modified 2025-10-07);\[6\] Microsoft account.microsoft.com and account.live.com/activity (Microsoft Q&A).

## 3. Table 2: Short links

| organization | domain | who can create links | can lead to | evidence | link |
|---|---|---|---|---|---|
| Microsoft | aka.ms (genuine SMS: "Recover at https://aka.ms/alcs") | not found in sources | not found in sources | secondary (Microsoft Q&A quoting a genuine alert) | https://learn.microsoft.com/en-us/answers/questions/4634242/is-******@accountprotection-microsoft-com-a-legiti \[28\] |

No first-party short-link domain was documented for Google, Walmart, McAfee, Citi, Capital One, Apple, Amazon, Chase, Bank of America, UPS, DHL, Norton, Best Buy or Medicare. Google Sites (sites.google.com) is not a short link, but any Google user can publish there. Kaspersky and the FBI (as reported by WBIW) document it hosting fake Google Support pages, so do not treat it as a trusted Google destination.\[7\]\[29\]

## 4. Table 3: Scam patterns

| organization | storyline | checkable sign | exact phrases | does genuine mail show it too? | suggested strength | link |
|---|---|---|---|---|---|---|
| Google | Fake subpoena/law-enforcement notice sent through Google's own systems (DKIM replay via OAuth app), 2025 | From no-reply@accounts.google.com AND a body link to sites.google.com AND subpoena/legal wording | "subpoena" (story) | no for the combination (genuine support links use support.google.com) | strong (combination only); caveat: real Google Sites shares use sites.google.com | https://www.kaspersky.com/blog/dkim-replay-attack-through-google-oauth/53392/ \[7\] |
| Google | Same campaign, FBI advice reported | Same | not found | no | strong (combination) | https://www.wbiw.com/2025/05/22/google-issues-urgent-warning-to-gmail-users-delete-fake-subpoena-emails-immediately/ \[29\] |
| McAfee | Fake auto-renewal invoice, "call to cancel" | Brand in body + free-mail sender (e.g. gmail.com) + phone number | "our McAfee plan is set to renew"; "36 Months subscription cycle" | no (McAfee says it never requires calling a number from an email) | strong | https://www.consumerfraudreporting.org/McAfee-auto-renewal-scam-2025-2026.php \[1\]\[30\] |
| McAfee | Lookalike domains | Sender domain contains "mcafee" but root is not on Table 1 | not found | no | strong | https://atomicmail.io/blog/mcafee-scam-email-how-to-spot-and-stop-it-fast \[31\] |
| Capital One | "Secure message" credential theft, sample dated 2025-07-04 | Brand in name/subject; link not on capitalone.com | "You Have a New Secure Message from Capital One" | unknown (Capital One may send secure-message notices) | weak alone; strong with non-capitalone.com link | https://www.pcrisk.com/removal-guides/32111-capital-one-secured-message-email-scam \[32\] |
| Capital One | "Approve your payment" | Lookalikes: capiialone[.]com, capitaIone[.]com, capital0ne[.]com | "Approve Your Payment Now" | unknown | strong for lookalike domain; weak for phrase | https://malwaretips.com/blogs/capital-one-approve-payment-scam-email/ \[33\] |
| Capital One | Rule logic (Sublime) | Display name/subject/sender local part matches "Capital.?One" or Levenshtein ≤2; link text like "log in", "confirm", "restore access" pointing off capitalone.com | "i recongize it", "something's wrong" (link text in rule) | no for off-domain login links | strong (link part) | https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_capitalone.yml \[34\] |
| Bank of America | Forged From on free-mail, Reply-To spoofed to bankofamerica.com | From domain gmail.com + display name "Bank of America" | "Want to confirm this email is from Bank of America?" (copied from genuine footer) | yes (phrase is genuine footer text) | strong for sender; weak for phrase | https://diswww.mit.edu/menelaus.mit.edu/zbugs/208763 \[35\] |
| Bank of America | "Account Guard" campaign, Aug 2026, typo domain | Sender onlinebanking@ealerts[.]bkofamerica[.]com | "restricted" (story) | no for the domain | strong (lookalike) | https://www.checkmylink.gr/en/articles/bank-of-america-scams-how-they-work-and-how-to-protect-your-account \[36\] |
| Chase | Card-services impersonation (Sublime) | Display name like "chase sapphire", "chase card services", "echase" from non-Chase domain | not found | yes for display names on genuine mail; no from non-Chase domains | strong only with domain mismatch | https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_chase.yml \[37\] |
| Microsoft | Fake sign-in alert asking for a reply/call (no links) | "Microsoft" in name/subject/body + "Unusual activity" or "Country/region: ... IP address:" + free-mail sender + zero links | "Unusual activity" | yes (genuine alerts say "unusual sign-in activity") | strong only with free-mail sender | https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_microsoft_fake_sign_in_alert.yml \[38\] |
| DHL | Delivery notice impersonation (Sublime) | "DHL" in name or short sender domain, or subjects like "DHL notification", not from DHL domains | "DHL notification" | yes (genuine DHL subjects) | weak alone | https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_dhl.yml \[39\] |
| DHL | Free-mail sender | Sender on gmail/yahoo using DHL name | not found | no (DHL: never uses free-mail) | strong | https://www.dhl.com/gb-en/home/footer/fraud-awareness.html \[3\] |
| UPS | Phishing with genuine ups.com links (2021, older than 24 months) | Sender domain containing "unitedparcelservice" but not ups.com; Office document download | not found | no | strong (domain) | https://www.tomsguide.com/uk/news/ups-tracking-malware \[40\] |
| Amazon | Business imposter: "Amazon rep" about fraudulent purchases (mostly phone) | Brand + phone number + "suspicious purchase" | not found | unknown | weak | https://consumer.ftc.gov/consumer-alerts/2025/08/business-and-government-impersonators-go-after-older-adults-life-savings \[41\] |
| Amazon | AWS SES sending as anyone (forum lead) | Header "via amazonses.com" with non-Amazon From | not found | yes (many companies use SES) | weak | https://community.shopify.com/t/is-domainservices360-org-legitimate-site/207302 \[42\] |
| Apple | Calendar invite spam; pasting commands into Terminal | Attachment type .ics from unknown sender; body text asking to paste into Terminal | not found | yes for .ics generally | weak (.ics), strong (Terminal instruction) | https://support.apple.com/en-us/102568 \[43\] |
| Walmart | Survey and "Walmart Foundation" grant scams | Brand + survey/grant + non-walmart.com sender | not found | yes (Walmart does send surveys) | weak | https://lifelock.norton.com/learn/fraud/walmart-scams \[25\] |
| Multiple | Suspicious-subject list (Sublime static file) | Subject contains listed strings | "account has been limited"; "delivery attempt"; "document is ready for signature" | yes (DocuSign, carriers use similar) | weak | https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_wise.yml \[44\] |

## 5. Table 4: Never-do statements

| organization | exact quote | link | date |
|---|---|---|---|
| McAfee | "We'll never ask you to confirm personal details" | https://www.mcafee.com/en-us/cyber-scam/customer-scam-awareness.html | undated\[1\] |
| McAfee | "We'll never require you to call a phone number in an email or text" | same | undated\[1\] |
| McAfee | "Customer service will never request your SSN, address, or passwords" | same | undated\[1\] |
| Apple | "Apple never asks for this information to provide support." | https://support.apple.com/en-us/102568 | undated\[43\] |
| Apple | "Never use Apple Gift Cards to make payments to other people." | same | undated\[43\] |
| Apple | "Apple will never ask you to disable any security feature" (key phrase) | same | undated\[43\] |
| Google | "Google will never send an unsolicited message asking you to provide your password" (key phrase) | https://support.google.com/adsense/answer/12062038?hl=en | undated\[8\] |
| Google | "Google never asks you to provide personal information." | https://support.google.com/paymentscenter/answer/9034656?hl=en | undated\[45\] |
| Amazon | "Amazon will never ask for personal information to be supplied by e-mail." | https://www.amazon.com.be/-/en/gp/help/customer/display.html/ref=hp_gt_pt_idamznemail_be/?nodeId=G4YFYCCNUSENA23B | undated\[11\] |
| Amazon (AWS) | "Amazon and AWS never request sensitive information over email." | https://repost.aws/knowledge-center/amazon-spoofed-email | undated\[46\] |
| DHL | "We never use @gmail, @yahoo or other free email services to send emails." | https://www.dhl.com/rs-en/home/footer/fraud-awareness.html | undated\[3\] |
| DHL | "We never link to a website other than our own" (key phrase) | https://www.dhl.com/us-en/home/footer/fraud-awareness.html | undated\[47\] |
| UPS | "UPS does not request payments, personal information" (key phrase) | https://www.ups.com/us/en/support/shipping-support/legal-terms-conditions/fight-fraud | 2025-10-07\[6\] |
| Bank of America | "Bank of America will never ask for payment" (key phrase; recruiting page) | https://careers.bankofamerica.com/en-us/job-recruitment-scams | undated\[22\] |
| Capital One (UK entity) | "We'll never ask for your PIN or online password" | https://www.capitalone.co.uk/support/computer-security | undated\[48\] |
| Walmart, Citi, Chase, Microsoft, Norton, Best Buy, Medicare | not found on an official page | n/a | n/a |

## 6. Common words in names (do not flag on name alone)
- **Google:** "googled" as a verb; Google Workspace/Gmail users on gmail.com are ordinary people, not Google.
- **Walmart:** Walmart Marketplace sellers and suppliers mention Walmart in their own mail.
- **McAfee:** a surname (e.g. a person named McAfee).
- **Citi:** appears inside "Citizens" (Citizens Bank is a separate bank), "City", "Citizen".
- **Capital One:** "capital" is a common word; Capital One Arena; "Capital One Shopping" is genuine.
- **Microsoft:** outlook.com and hotmail.com are personal mailboxes (general knowledge), so anyone can send from them.
- **Apple:** Apple Valley, "Big Apple", Applebee's, apple orchards and recipes; icloud.com, me.com and mac.com are personal mailboxes (Apple page lists them as user inboxes).\[43\]
- **Amazon:** Amazon River; amazonses.com carries mail for many unrelated companies.\[42\]
- **Chase:** first name and surname (e.g. "Chase Smith"); Chase Center.
- **Bank of America:** Bank of America Plaza/Stadium names; Merrill mail (general knowledge: a BofA company).
- **UPS:** substring of "groups", "updates", "startups", "cups", "backups". Match only the whole word "UPS".
- **DHL:** rarely ambiguous.
- **Norton/LifeLock:** surname; Norton Healthcare; Norton Rose Fulbright (law firm); Norton motorcycles.
- **Best Buy/Geek Squad:** "best buy" as an ordinary phrase ("the best buy of the year"); "geek".
- **Medicare:** Medicare Advantage and Part D insurers (Humana, UnitedHealthcare, Aetna and others) legitimately use "Medicare" in names and subjects (general knowledge); the FTC's 2025-2026 older-consumers report also notes no-loss phone scam reports "were often about scams impersonating Medicare, banks, Amazon, and the FTC".

## 7. Data block (official and secondary rows only)

```json
{
  "sending_domains": [
    {"organization":"McAfee","domain":"mcafee.com","used_for":"logins, passcodes, product news, downloads, support, ID protection","shared":"no","evidence":"official","link":"https://www.mcafee.com/en-us/cyber-scam/customer-scam-awareness.html","date":"undated"},
    {"organization":"McAfee","domain":"mcafeemobilesecurity.com","used_for":"mobile app mail","shared":"no","evidence":"official","link":"https://www.mcafee.com/en-us/cyber-scam/customer-scam-awareness.html","date":"undated"},
    {"organization":"McAfee","domain":"adobe-campaign.com","used_for":"marketing (exact address mcafeeinc-mkt-prod2@adobe-campaign.com only)","shared":"yes","evidence":"official","link":"https://www.mcafee.com/en-us/cyber-scam/customer-scam-awareness.html","date":"undated"},
    {"organization":"McAfee","domain":"adobe.com","used_for":"marketing (exact address info@protect.mcafee.com.cname.campaign.adobe.com only)","shared":"yes","evidence":"official","link":"https://www.mcafee.com/en-us/cyber-scam/customer-scam-awareness.html","date":"undated"},
    {"organization":"McAfee","domain":"email-ssl.com","used_for":"marketing (exact address mcafee@mail.email-ssl.com only)","shared":"yes","evidence":"official","link":"https://www.mcafee.com/en-us/cyber-scam/customer-scam-awareness.html","date":"undated"},
    {"organization":"Norton/LifeLock","domain":"norton.com","used_for":"account, ID protection, marketing, subscriptions","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"nortonlifelock.com","used_for":"account and product mail","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"securenorton.com","used_for":"account and product mail","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"lifelock.com","used_for":"LifeLock mail","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"nortonstore.hk","used_for":"regional store","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"nortonstore.cn","used_for":"regional store","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"nortonstore.tw","used_for":"regional store","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"nortonstore.kr","used_for":"regional store","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"nortonstore.jp","used_for":"regional store","shared":"no","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"zuberance.com","used_for":"vendor","shared":"yes","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"ifeelgoods.com","used_for":"vendor (rewards)","shared":"yes","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"trustpilot.com","used_for":"vendor (reviews)","shared":"yes","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"club-off.com","used_for":"vendor","shared":"yes","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"onetrust.com","used_for":"vendor (m.onetrust.com, consent)","shared":"yes","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"cleverbridge.com","used_for":"vendor (billing)","shared":"yes","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"Norton/LifeLock","domain":"creditview.co.uk","used_for":"vendor (credit)","shared":"yes","evidence":"official","link":"https://support.norton.com/sp/en/us/home/current/solutions/v71088498","date":"2026-11-02"},
    {"organization":"DHL","domain":"dhl.com","used_for":"shipment and company mail","shared":"no","evidence":"official","link":"https://www.dhl.com/gb-en/home/footer/fraud-awareness.html","date":"undated"},
    {"organization":"DHL","domain":"dpdhl.com","used_for":"group mail","shared":"no","evidence":"official","link":"https://www.dhl.com/gb-en/home/footer/fraud-awareness.html","date":"undated"},
    {"organization":"DHL","domain":"dhl-news.com","used_for":"news","shared":"no","evidence":"official","link":"https://www.dhl.com/gb-en/home/footer/fraud-awareness.html","date":"undated"},
    {"organization":"DHL","domain":"dhlecommerce.co.uk","used_for":"UK eCommerce (ship.)","shared":"no","evidence":"official","link":"https://www.dhl.com/gb-en/home/footer/fraud-awareness.html","date":"undated"},
    {"organization":"DHL","domain":"dhl.de","used_for":"country mail","shared":"no","evidence":"official","link":"https://www.dhl.com/gb-en/home/footer/fraud-awareness.html","date":"undated"},
    {"organization":"DHL","domain":"dhl.fr","used_for":"country mail","shared":"no","evidence":"official","link":"https://www.dhl.com/gb-en/home/footer/fraud-awareness.html","date":"undated"},
    {"organization":"DHL","domain":"dhl.ae","used_for":"country mail","shared":"no","evidence":"official","link":"https://www.dhl.com/gb-en/home/footer/fraud-awareness.html","date":"undated"},
    {"organization":"UPS","domain":"ups.com","used_for":"notifications","shared":"no","evidence":"official","link":"https://www.ups.com/vi/en/support/shipping-support/legal-terms-conditions/learn-to-recognize-fraud","date":"undated"},
    {"organization":"UPS","domain":"upsemail.com","used_for":"notifications/marketing","shared":"no","evidence":"official","link":"https://www.ups.com/vi/en/support/shipping-support/legal-terms-conditions/learn-to-recognize-fraud","date":"undated"},
    {"organization":"Microsoft","domain":"microsoft.com","used_for":"account security alerts (accountprotection.microsoft.com)","shared":"no","evidence":"official","link":"https∶//support.microsoft.com/en-us/account-billing/what-happens-if-there-s-an-unusual-sign-in-to-your-account-eba43e04-d348-b914-1e95-fb5052d3d8f0","date":"undated"},
    {"organization":"Google","domain":"google.com","used_for":"Google mail incl. Ads, AdSense, Pay, account alerts","shared":"no","evidence":"official","link":"https://support.google.com/adsense/answer/12062038?hl=en","date":"undated"},
    {"organization":"Amazon","domain":"amazon.com","used_for":"orders, account","shared":"no","evidence":"official","link":"https://www.amazon.in/gp/help/customer/display.html?nodeId=T2lyJhZQjQhnJlWdJ3","date":"undated"},
    {"organization":"Amazon","domain":"amazon.in","used_for":"orders, account (India)","shared":"no","evidence":"official","link":"https://www.amazon.in/gp/help/customer/display.html?nodeId=T2lyJhZQjQhnJlWdJ3","date":"undated"},
    {"organization":"Amazon","domain":"amazonpay.in","used_for":"Amazon Pay India","shared":"no","evidence":"official","link":"https://www.amazon.in/gp/help/customer/display.html?nodeId=T2lyJhZQjQhnJlWdJ3","date":"undated"},
    {"organization":"Amazon","domain":"amazon.com.au","used_for":"orders, account (Australia)","shared":"no","evidence":"official","link":"https://www.amazon.com.au/gp/help/customer/display.html?nodeId=G4YFYCCNUSENA23B","date":"undated"},
    {"organization":"Amazon","domain":"amazon.com.be","used_for":"orders, account (Belgium)","shared":"no","evidence":"official","link":"https://www.amazon.com.be/-/en/gp/help/customer/display.html/ref=hp_gt_pt_idamznemail_be/?nodeId=G4YFYCCNUSENA23B","date":"undated"},
    {"organization":"Amazon","domain":"amazon.fr","used_for":"orders, account (France)","shared":"no","evidence":"official","link":"https://www.amazon.com.be/-/en/gp/help/customer/display.html/ref=hp_gt_pt_idamznemail_be/?nodeId=G4YFYCCNUSENA23B","date":"undated"},
    {"organization":"Chase","domain":"chase.com","used_for":"fraud alerts (chase@fraudalert.chase.com)","shared":"no","evidence":"official","link":"https://x.com/ChaseSupport/status/1399692978030010369","date":"2021-06"},
    {"organization":"Bank of America","domain":"bofa.com","used_for":"recruiting only","shared":"no","evidence":"official","link":"https://careers.bankofamerica.com/en-us/job-recruitment-scams","date":"undated"},
    {"organization":"Bank of America","domain":"bankofamerica.com","used_for":"service and marketing (emcom., ealerts.)","shared":"no","evidence":"secondary","link":"https∶//www·onlinethreatalerts.com/article/2018/4/25/beware-of-bank-of-america-contact-us-as-soon-as-possible-to-update-your-personal-information-scam/","date":"2018-04-25"},
    {"organization":"Citi","domain":"citi.com","used_for":"alerts, retail banking (info6.citi.com)","shared":"no","evidence":"secondary","link":"https://www.spam.org/complaint?uid=C-CITI-COM-5SZTKFD1L5","date":"2024-08-13"},
    {"organization":"Capital One","domain":"capitalone.com","used_for":"bank","shared":"no","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"capitalone.co.uk","used_for":"UK bank","shared":"no","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"capitaloneshopping.com","used_for":"shopping","shared":"no","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"capitalonesoftware.com","used_for":"software","shared":"no","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"capitalonebooking.com","used_for":"travel booking","shared":"no","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"capitalonetravel.com","used_for":"travel","shared":"no","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"olbanking.com","used_for":"online banking platform (Fiserv)","shared":"yes","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"bynder.com","used_for":"digital asset management","shared":"yes","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"gcs-web.com","used_for":"investor relations","shared":"yes","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Capital One","domain":"capitalonearena.com","used_for":"arena (not bank mail)","shared":"no","evidence":"secondary","link":"https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/","date":"undated"},
    {"organization":"Walmart","domain":"walmart.com","used_for":"orders, surveys","shared":"no","evidence":"secondary","link":"https://lifelock.norton.com/learn/fraud/walmart-scams","date":"undated"}
  ],
  "short_links": [
    {"organization":"Microsoft","domain":"aka.ms","who_can_create":"not found","can_lead_to":"not found","evidence":"secondary","link":"https://learn.microsoft.com/en-us/answers/questions/4634242/is-******@accountprotection-microsoft-com-a-legiti"}
  ]
}
```

Rule notes for the JSON: for rows marked "shared": "yes", accept only the exact address the brand names, and only with DKIM pass. Never accept the whole domain as proof of the brand.

### Answers to the cross-organization questions

**Q1. Best and worst signs.**
- **Strong:** a brand name in the display name or body while the sender is on a free-mail domain. DHL says it never uses free-mail, and Sublime's Microsoft rule uses the same test.\[3\]\[38\]
- **Strong:** a sender domain that contains the brand but whose root is not on the allow-list (e.g. capital0ne[.]com, ealerts[.]bkofamerica[.]com).\[36\]
- **Strong:** link text that names the brand while the link goes to a different root domain.\[34\]
- **Strong:** a phone number to call in a renewal or invoice message (McAfee).\[1\]
- **Strong:** asking for gift cards (Apple) or passwords (Google, Apple, Amazon).\[43\]\[45\]\[46\]
- **Weak:** urgency, threats of account closure, misspellings, generic greetings, logos (Capital One: phishing emails "may use official logos and headers"), "no-reply" senders, .ics invites and "via amazonses.com".\[49\] Genuine mail shows all of these.
- **Weak:** an SPF fail on its own, because forwarding breaks it.
- No published, measured false-positive rates were found for any of these signs.

**Q2. Open rules.** Sublime Security's sublime-rules (MIT license) has per-brand rules: impersonation_capitalone.yml, impersonation_chase.yml, impersonation_microsoft_fake_sign_in_alert.yml, impersonation_microsoft_credential_theft.yml, impersonation_dhl.yml and a Sublime-maintained IRS rule.\[14\]\[34\]\[37\]\[38\]\[39\]\[50\]\[51\]
- **How they work:** they match the brand in the display name, subject or sender (fuzzy match, Levenshtein ≤1 or 2). Then they exclude a list of legitimate root domains and skip "high trust" senders only when DMARC passes.\[34\]\[52\]\[53\]
- **What the app can and cannot copy:** many rules also call ML functions (logo detection, NLU intent, OCR) that a no-AI app cannot use.\[50\]\[51\] The parts that can be copied are display-name fuzzy matching, the root-domain exclusions, link-root checks and DMARC-pass conditions.
- SpamAssassin/KAM and Rspamd were not reviewed.

**Q3. Public domain lists.** Sublime's rules refer to a $high_trust_sender_root_domains list, but I did not open it, so its license and update date are not confirmed.\[15\] No other public, maintained list of brand sending or short-link domains was found.

**Q4. Scams aimed at older adults (last 24 months).**
- **FBI IC3 2025 (published April 2026):** 201,266 complaints from people 60+, with $7.748B in losses.\[16\] Ranked by loss:
  1. Investment fraud: $3,519,296,354 (16,926 complaints)\[16\]
  2. Tech/customer support: $1,040,730,043 (21,333 complaints, the most of any type)\[16\]
  3. Confidence/romance: $584,032,745 (10,188 complaints, IC3 60+ table)
  4. Government impersonation: $413,206,251 (8,628 complaints, IC3 60+ table)
- **Conflict on growth:** the IC3 elder fraud brochure says the $7.7B "represents a 37 percent increase in losses over losses reported in 2024" (average loss "exceeded $38,000"). Other summaries say complaints rose 37% and losses rose 59%.\[16\]\[54\] AARP says "about a 60 percent increase".\[55\]
- **FTC (report to Congress, October 2026):** the FTC's Oct 19, 2026 press release says older adults' reported losses rose "from about $600 million in 2020 to approximately $3 billion in 2025", and investment scam losses "jumped 42% in 2025 to over $1 billion". By dollars the order is investment, then government impersonation, then business impersonation. By number of loss reports, online shopping comes first.
  - FTC, SSA and FBI impersonation losses (all ages) were $161M, $144M and $28M. Older adults accounted for 92%, 85% and 75% of those losses where age was given.\[18\]
  - Older adults' aggregate reported text-scam losses were "up 61% compared to 2024" (ppc.land puts the 2025 total at $296 million), and the FTC report says the largest share of these loss reports involved "texts impersonating well-known businesses (31%), particularly Amazon, Apple, and banks."
- **FTC Data Spotlight (Aug 7, 2025), 2024 data:** of older adults who lost $10K or more to business or government imposters, 41% said contact started by phone and 13% by email. 33% paid with cryptocurrency.\[56\]

**Q5. Forwarding and "on behalf of".** This is general knowledge, not tested in this research.
- Forwarding often breaks SPF.
- Mailing lists that change the subject line or add a footer break DKIM, so DMARC fails even though the mail is genuine.
- Vendor sending services (Adobe Campaign, AWS SES, Cleverbridge) make genuine mail show third-party domains.
- Kaspersky's Google case shows the reverse problem: forged mail can pass DKIM through replay.\[7\]
- **For the app:** use the provider's final DMARC result rather than raw SPF, never treat a single SPF fail as "scam", and add a user-confirmed allow-list.

## 8. Not confirmed (and where to look next)
- **Priority 1:**
  - Walmart official sender list: try corporate.walmart.com fraud-alerts and walmart.com help.
  - Citi: try citi.com "Report Fraud/Security Center".
  - Capital One official list: try capitalone.com/digital/identity-protection and the Suspicious Communications form page.
  - Google full list of other Google sending domains (e.g. youtube.com, google mail for Workspace billing). Not found.
  - McAfee page: the full page body did not load past navigation; the list was read from the search snippet of the official URL. Reopen it to confirm.
- **Priority 2:**
  - Apple sending domains: try support.apple.com/102406 "identify legitimate App Store emails".
  - Amazon US page: blocked automated access.
  - Chase on chase.com: not found.
  - Bank of America customer-mail domains: not on an official page.
  - UPS full address list (pkginfo@ups.com etc.): third-party only.
  - Best Buy/Geek Squad: not found.
  - Medicare (medicare.gov, CMS): not researched.
  - Microsoft domains beyond accountprotection: not found.
  - Short-link creation policies for aka.ms, amzn.to, goo.gl and others: not found.
  - Exact scam phrases for Norton, Best Buy and Medicare: not found.
- **DMARC:** no DNS lookups possible; run `dig TXT _dmarc.<domain>` for every Table 1 domain.
- **Rules:** SpamAssassin/KAM (try mcgrail.com KAM.cf) and Rspamd (try rspamd.com and its GitHub repo) were not reviewed. The Sublime rule files for Walmart, McAfee, Norton, Best Buy, Bank of America, Citi, Google, Amazon, Apple and UPS were not opened.
- **AARP's own older-adult rankings:** only AARP's coverage of FBI data was read.
- **Priority 3: not reached, all organizations:**
  - U.S. Bank, PNC, Truist, TD Bank, Discover, Navy Federal, USAA, Charles Schwab, Fidelity, Vanguard
  - Zelle, Cash App, Western Union, MoneyGram, Stripe, Square, Intuit/QuickBooks/TurboTax
  - eBay, Target, Home Depot, Lowe's, Etsy, Temu
  - AT&T, Verizon, T-Mobile, Comcast/Xfinity, Spectrum
  - Disney+, Hulu, Spotify, YouTube, Yahoo/AOL, LinkedIn, WhatsApp, X, Dropbox, Adobe
  - CVS, Walgreens, UnitedHealthcare, Humana, Aetna, Cigna, Blue Cross Blue Shield, Kaiser Permanente, AARP, State Farm, GEICO, Progressive, Allstate
  - E-ZPass, FasTrak, SunPass, major airlines, Booking.com, Airbnb
  - Social Security, IRS (only a Sublime rule was seen, which excludes govdelivery.com), USPS, VA, FTC, FEMA, state DMVs, state unemployment offices, courts/jury duty\[51\]
  - Coinbase, Binance, Kraken, MetaMask, Ledger, Trezor
  - Start each with the organization's own "report phishing / recognize fraud" page, then the matching Sublime brand rule.

## Sources

1. [How to Recognize McAfee Scam Emails & Fake Popups](https://www.mcafee.com/en-us/cyber-scam/customer-scam-awareness.html)
2. [Verify that an email you receive from Norton is legitimate](https://support.norton.com/sp/en/us/home/current/solutions/v71088498)
3. [Fraud Awareness - DHL - Serbia](https://www.dhl.com/rs-en/home/footer/fraud-awareness.html)
4. [Fraud Awareness - DHL - United Kingdom](https://www.dhl.com/gb-en/home/footer/fraud-awareness.html)
5. [Learn To Recognize Fraud](https://www.ups.com/vi/en/support/shipping-support/legal-terms-conditions/learn-to-recognize-fraud)
6. [Protect Yourself From Fraud and Scams | UPS - United States](https://www.ups.com/us/en/support/shipping-support/legal-terms-conditions/fight-fraud?srch_phr=en&srch_pos=209)
7. [How phishing emails are sent from no-reply@accounts.google.com](https://www.kaspersky.com/blog/dkim-replay-attack-through-google-oauth/53392/)
8. [Suspicious emails or calls claiming to be from Google AdSense - Google AdSense Help](https://support.google.com/adsense/answer/12062038?hl=en)
9. [What happens if there's an unusual sign-in to your account](https://support.microsoft.com/en-us/account-billing/what-happens-if-there-s-an-unusual-sign-in-to-your-account-eba43e04-d348-b914-1e95-fb5052d3d8f0)
10. [Identifying Whether an Email, Phone Call, Text Message, WhatsApp Message or Webpage is from Amazon - Amazon Customer Service](https://www.amazon.com.au/gp/help/customer/display.html?nodeId=G4YFYCCNUSENA23B)
11. [Identifying Whether an Email, Phone Call, Text Message, or Webpage is from Amazon - Amazon Customer Service](https://www.amazon.com.be/-/en/gp/help/customer/display.html/ref=hp_gt_pt_idamznemail_be/?nodeId=G4YFYCCNUSENA23B)
12. [Protecting Yourself from Scams - Amazon Customer Service](https://www.amazon.in/gp/help/customer/display.html?nodeId=T2lyJhZQjQhnJlWdJ3)
13. [Chase Support on X: "@jimbocndn 1/2 This is a phishing attempt. Typically, fraud alert emails are sent using the domain chase@fraudalert.chase.com, and fraud alert SMS/text messages are sent using short code 72166. In an effort to help others and for your security, please send the" / X](https://x.com/ChaseSupport/status/1399692978030010369)
14. [GitHub - sublime-security/sublime-rules: Sublime rules for email attack detection, prevention, and threat hunting. · GitHub](https://github.com/sublime-security/sublime-rules)
15. [Brand impersonation: Capital One\<!-- --\>](https://sublime.security/feeds/core/detection-rules/brand-impersonation-capital-one-d53848e4/)
16. [Elder Fraud Statistics (2025 IC3 Data)](https://clearmoneyguide.com/elder-fraud-statistics/)
17. [Elder Fraud: Scams Targeting Seniors and How to Report Them](https://www.recordinglaw.com/us-laws/scams-and-fraud/elder-fraud/)
18. [FTC Elder Fraud Report: Older Adults' Reported Losses Hit \$3B](https://www.recordinglaw.com/news/ftc-older-adults-fraud-report-2026/)
19. [Adults 60 and older reported investment scam losses of more than \$1 billion in 2025, up 42%, and the FTC says reported fraud losses for the group reached about \$3 billion - NewsBreak](https://newsbreak.com/the-money-overview-380442759/5083627278534-adults-60-and-older-reported-investment-scam-losses-of-more-than-1-billion-in-2025-up-42-and-the-ftc-says-reported-fraud-losses-for-the-group-reached-about-3-billion)
20. [Chase Fraud Alert Email: Real or Phishing? (2026)](https://safebrowz.com/blog/chase-bank-phishing-email-scam)
21. [Protect against fraud, phishing & spoofing - Google Pay Send Help](https://support.google.com/pay/send/answer/6285511?hl=en%3D)
22. [Job Recruitment Scams: Protect Yourself From Fake Job Scams](https://careers.bankofamerica.com/en-us/job-recruitment-scams)
23. [The "Bank of America Contact us as Soon as Possible to Update Your Personal Information" Email](https://www.onlinethreatalerts.com/article/2018/4/25/beware-of-bank-of-america-contact-us-as-soon-as-possible-to-update-your-personal-information-scam/)
24. [Spam.org - Registrar Complaint - citi.com](https://www.spam.org/complaint?uid=C-CITI-COM-5SZTKFD1L5)
25. [13 Walmart scams to watch out for - LifeLock - Norton](https://lifelock.norton.com/learn/fraud/walmart-scams)
26. [Received an email, is it legit? someone h… - Apple Community](https://discussions.apple.com/thread/255327419)
27. [Fake Google Security Alert Email: Check Without Clicking](https://guard.io/blog/fake-google-security-alert-email)
28. [Is \*\*\*\*\*\*@accountprotection.microsoft.com a legitimate email account?? - Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/4634242/is-******@accountprotection-microsoft-com-a-legiti)
29. [Google issues urgent warning to Gmail users: delete fake subpoena emails immediately](https://www.wbiw.com/2025/05/22/google-issues-urgent-warning-to-gmail-users-delete-fake-subpoena-emails-immediately/)
30. [Email Scam: Did you receive an Email claiming our McAfee plan is set to renew. We'll be billing USD 460.11 for the 36 Months subscription cycle](https://www.consumerfraudreporting.org/McAfee-auto-renewal-scam-2025-2026.php)
31. [McAfee Scam Email: How to Spot & Stop It Fast](https://atomicmail.io/blog/mcafee-scam-email-how-to-spot-and-stop-it-fast)
32. [Capital One - Secured Message Email Scam - Removal and recovery steps (updated)](https://www.pcrisk.com/removal-guides/32111-capital-one-secured-message-email-scam)
33. [Don't Fall For The Capital One "Approve Payment" Scam Email](https://malwaretips.com/blogs/capital-one-approve-payment-scam-email/)
34. [sublime-rules/detection-rules/impersonation\_capitalone.yml at main · sublime-security/sublime-rules · GitHub](https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_capitalone.yml)
35. [\[208763\] in Zephyr\_Bugs](https://diswww.mit.edu/menelaus.mit.edu/zbugs/208763)
36. [Bank of America Scams: Urgent Warning for All Account Holders](https://www.checkmylink.gr/en/articles/bank-of-america-scams-how-they-work-and-how-to-protect-your-account)
37. [sublime-rules/detection-rules/impersonation\_chase.yml at main · sublime-security/sublime-rules · GitHub](https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_chase.yml)
38. [sublime-rules/detection-rules/impersonation\_microsoft\_fake\_sign\_in\_alert.yml at main · sublime-security/sublime-rules · GitHub](https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_microsoft_fake_sign_in_alert.yml)
39. [sublime-rules/detection-rules/impersonation\_dhl.yml at main · sublime-security/sublime-rules · GitHub](https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_dhl.yml)
40. [Waiting for a package? Don't click this phony UPS email](https://www.tomsguide.com/uk/news/ups-tracking-malware)
41. [Business and government impersonators go after older adults’ life savings](https://consumer.ftc.gov/consumer-alerts/2025/08/business-and-government-impersonators-go-after-older-adults-life-savings)
42. [is domainservices360.org legitimate site](https://community.shopify.com/t/is-domainservices360-org-legitimate-site/207302)
43. [Recognize and avoid social engineering schemes including phishing messages, phony support calls, and other scams - Apple Support](https://support.apple.com/en-us/102568)
44. [sublime-rules/detection-rules/impersonation\_wise.yml at main · sublime-security/sublime-rules · GitHub](https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_wise.yml)
45. [Identify fake Google payments center emails - Google payments center help](https://support.google.com/paymentscenter/answer/9034656?hl=en)
46. [Identify potentially spoofed Amazon emails](https://repost.aws/knowledge-center/amazon-spoofed-email)
47. [Fraud Awareness - DHL - United States of America](https://www.dhl.com/us-en/home/footer/fraud-awareness.html)
48. [Computer Security - Capital One](https://www.capitalone.co.uk/support/computer-security)
49. [Commitment to Identity Security](https://www.capitalone.com/digital/identity-protection/)
50. [sublime-rules/detection-rules/impersonation\_microsoft\_credential\_theft.yml at main · sublime-security/sublime-rules · GitHub](https://github.com/sublime-security/sublime-rules/blob/main/detection-rules/impersonation_microsoft_credential_theft.yml)
51. [Brand impersonation: Internal Revenue Service](https://detection.fyi/sublime-security/sublime-rules/brand_impersonation_irs/)
52. [Brand impersonation: Trust Wallet](https://detection.fyi/sublime-security/sublime-rules/brand_impersonation_trust_wallet/)
53. [Brand impersonation: KnowBe4](https://detection.fyi/sublime-security/sublime-rules/brand_impersonation_knowbe4/)
54. [Elder Fraud: Tech Support, Impersonation & Gold Couriers](https://pegahukuk.com/elder-fraud-tech-support-government-impersonation/)
55. [FBI Report: Internet Crime Losses Hit \$20.9 Billion](https://www.aarp.org/money/scams-fraud/fbi-ftc-report-2025-losses/)
56. [false alarm real scam how scammers are stealing older adults life savings](https://ftc.gov/news-events/data-visualizations/data-spotlight/2025/08/false-alarm-real-scam-how-scammers-are-stealing-older-adults-life-savings)
