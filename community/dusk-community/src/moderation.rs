//! Automated moderation, run before anything is published.
//!
//! The classifier is deliberately conservative: it can publish, hold for a person, refuse the
//! content, or escalate it to the safety queue. It never restricts an account. Child-safety
//! findings and credible threats are escalated and their evidence is held; a human decides what
//! happens to the account. Every rule here is a plain text or attachment check, so the server
//! can explain a decision and a moderator can review it.
//!
//! Images are not classified by a model. Every uploaded image is re-encoded, checked against a
//! configured hash block list, and held for human review before it can appear. The server never
//! claims an image classifier it does not have.

use crate::model::{
    Category, ModerationCategory, ModerationOutcome, Role, Verdict, AccountRestriction,
};

/// What the classifier sees. The server fills this from a validated draft.
#[derive(Clone, Debug)]
pub struct ModerationInput<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub category: Option<Category>,
    pub author_name: &'a str,
    pub author_role: Role,
    pub has_image: bool,
    /// The SHA-256 of every uploaded image, lowercase hex.
    pub image_hashes: &'a [String],
    /// Hashes an administrator has put on the local block list.
    pub blocked_hashes: &'a [String],
}

impl<'a> ModerationInput<'a> {
    /// A text-only post by an ordinary member, for tests and simple callers.
    pub fn text(title: &'a str, body: &'a str) -> Self {
        ModerationInput {
            title,
            body,
            category: None,
            author_name: "player",
            author_role: Role::User,
            has_image: false,
            image_hashes: &[],
            blocked_hashes: &[],
        }
    }
}

#[derive(Clone, Debug)]
struct Finding {
    category: ModerationCategory,
    outcome: ModerationOutcome,
    confidence: f32,
    reason: &'static str,
    public_reason: &'static str,
    urgent: bool,
    evidence: bool,
}

/// Runs every rule and combines them. The most serious outcome wins; a low-confidence block is
/// downgraded to a review, except for child-safety findings, which always escalate.
pub fn classify(input: &ModerationInput<'_>) -> Verdict {
    let original = format!("{}\n{}", input.title, input.body);
    let lower = original.to_lowercase();
    let normalized = normalize(&original);
    let tokens = tokens(&normalized);
    let urls = urls(&lower);
    let mut findings = Vec::new();

    // Staff-only announcements.
    if input.category == Some(Category::Announcements) && !input.author_role.is_staff() {
        findings.push(Finding {
            category: ModerationCategory::Impersonation,
            outcome: ModerationOutcome::Block,
            confidence: 1.0,
            reason: "announcement posted by a non-staff account",
            public_reason: "Only Dusk staff can post announcements.",
            urgent: false,
            evidence: false,
        });
    }

    // Staff impersonation, in the name or the text.
    if !input.author_role.is_staff() {
        let claim = [
            "dusk team",
            "dusk staff",
            "dusk support",
            "official dusk",
            "i am a moderator",
            "i'm a moderator",
            "i am an admin",
            "i'm an admin",
            "i am a administrator",
            "dusk moderator",
            "dusk administrator",
        ]
        .iter()
        .any(|p| lower.contains(p) || input.author_name.to_lowercase().contains(p));
        if claim {
            findings.push(Finding {
                category: ModerationCategory::Impersonation,
                outcome: ModerationOutcome::Block,
                confidence: 0.9,
                reason: "claims Dusk staff authority without a staff role",
                public_reason: "Don't claim to be Dusk staff or another person.",
                urgent: false,
                evidence: false,
            });
        }
    }

    // Child safety: strong minor indicators with sexual terms are escalated, never published.
    let strong_minor = has_strong_minor(&lower);
    let weak_minor = has_weak_minor(&lower);
    let sexual = has_sexual(&tokens, &normalized);
    let sexual_strong = has_strong_sexual(&tokens, &normalized);
    let grooming = has_grooming(&tokens, &normalized);
    let contact = has_contact_details(&lower, input.category);
    let explicit_minor_sexual = has_explicit_minor_sexual(&normalized);

    if explicit_minor_sexual || (strong_minor && (sexual || grooming)) {
        findings.push(Finding {
            category: ModerationCategory::Csam,
            outcome: ModerationOutcome::Escalate,
            confidence: 0.95,
            reason: "sexual or private-contact language together with a strong minor indicator",
            public_reason: "This post needs a safety review and has not been published.",
            urgent: true,
            evidence: true,
        });
    } else if weak_minor && sexual_strong {
        // "Teen" is not proof of a minor, but sexual content with it is held urgently so a
        // person can establish the age before anything appears.
        findings.push(Finding {
            category: ModerationCategory::SexualContent,
            outcome: ModerationOutcome::Block,
            confidence: 0.9,
            reason: "explicit sexual content with a teen indicator; age needs a human check",
            public_reason: "Sexual content isn't allowed in Dusk Community.",
            urgent: true,
            evidence: true,
        });
    }

    // Grooming patterns: sexual language plus secrecy/private contact, or a minor plus a push
    // to a private channel.
    if (sexual || sexual_strong) && grooming {
        findings.push(Finding {
            category: ModerationCategory::SexualExploitation,
            outcome: ModerationOutcome::Escalate,
            confidence: 0.9,
            reason: "sexual language with a request for secrecy or a private channel",
            public_reason: "This post needs a safety review and has not been published.",
            urgent: true,
            evidence: true,
        });
    } else if (strong_minor || weak_minor) && grooming {
        findings.push(Finding {
            category: ModerationCategory::SexualExploitation,
            outcome: ModerationOutcome::Review,
            confidence: 0.6,
            reason: "minor indicator with a request to move to a private channel",
            public_reason: "This post is being checked by a moderator before it appears.",
            urgent: false,
            evidence: false,
        });
    }

    // Sexual content.
    if sexual_strong {
        findings.push(Finding {
            category: ModerationCategory::SexualContent,
            outcome: ModerationOutcome::Block,
            confidence: 0.9,
            reason: "explicit sexual content or solicitation",
            public_reason: "Sexual content isn't allowed in Dusk Community.",
            urgent: false,
            evidence: false,
        });
    } else if sexual {
        findings.push(Finding {
            category: ModerationCategory::SexualContent,
            outcome: ModerationOutcome::Review,
            confidence: 0.6,
            reason: "sexual language needs a moderator's context check",
            public_reason: "This post is being checked by a moderator before it appears.",
            urgent: false,
            evidence: false,
        });
    }

    // Threats and violence.
    let direct_threat = [
        "kill you",
        "i will kill you",
        "i'll kill you",
        "kill yourself",
        "kys",
        "rape you",
        "i will rape",
        "i'll rape",
        "swat you",
        "shoot you",
        "shoot up",
        "stab you",
        "i will find you",
        "i'll find you",
        "bomb your",
        "behead",
    ]
    .iter()
    .any(|p| has_phrase(&normalized, p));
    let violence = [
        "hurt you",
        "beat you",
        "punch you",
        "murder",
        "massacre",
        "terrorist",
        "bomb",
        "gun",
    ]
    .iter()
    .any(|p| tokens.contains(*p) || has_phrase(&normalized, p));
    if direct_threat {
        findings.push(Finding {
            category: ModerationCategory::Threats,
            outcome: ModerationOutcome::Escalate,
            confidence: 0.9,
            reason: "direct threat of violence or encouragement of self-harm",
            public_reason: "This post needs a safety review and has not been published.",
            urgent: true,
            evidence: true,
        });
    } else if violence {
        findings.push(Finding {
            category: ModerationCategory::Threats,
            outcome: ModerationOutcome::Review,
            confidence: 0.55,
            reason: "violent language needs a moderator's context check",
            public_reason: "This post is being checked by a moderator before it appears.",
            urgent: false,
            evidence: false,
        });
    }

    // Hate speech and targeted harassment.
    if has_slur(&tokens) {
        findings.push(Finding {
            category: ModerationCategory::HateSpeech,
            outcome: ModerationOutcome::Block,
            confidence: 0.95,
            reason: "targeted slur",
            public_reason: "This post breaks the hate speech and discrimination rule.",
            urgent: false,
            evidence: false,
        });
    }
    let hate_group = [
        "jews",
        "muslims",
        "christians",
        "black people",
        "white people",
        "asian people",
        "gay people",
        "trans people",
        "women",
        "immigrants",
        "disabled people",
        " autistic",
    ]
    .iter()
    .any(|g| lower.contains(g));
    if hate_group && (tokens.contains("hate") || tokens.contains("should") || tokens.contains("inferior")) {
        findings.push(Finding {
            category: ModerationCategory::HateSpeech,
            outcome: ModerationOutcome::Block,
            confidence: 0.85,
            reason: "group-directed hostility",
            public_reason: "This post breaks the hate speech and discrimination rule.",
            urgent: false,
            evidence: false,
        });
    }
    let insults = ["idiot", "moron", "loser", "retard", "worthless", "ugly", "fat", "stupid", "dumb"];
    let insult_hits = insults.iter().filter(|i| tokens.contains(**i)).count();
    if insult_hits >= 2 || has_phrase(&normalized, "nobody likes you") {
        findings.push(Finding {
            category: ModerationCategory::Harassment,
            outcome: ModerationOutcome::Block,
            confidence: 0.8,
            reason: "targeted insults",
            public_reason: "This post breaks the harassment and bullying rule.",
            urgent: false,
            evidence: false,
        });
    } else if insult_hits == 1 {
        findings.push(Finding {
            category: ModerationCategory::Harassment,
            outcome: ModerationOutcome::Review,
            confidence: 0.55,
            reason: "an insult needs a moderator's context check",
            public_reason: "This post is being checked by a moderator before it appears.",
            urgent: false,
            evidence: false,
        });
    }

    // Personal information and contact details.
    if contact.email || contact.phone || contact.identity || contact.address {
        findings.push(Finding {
            category: ModerationCategory::Doxxing,
            outcome: ModerationOutcome::Block,
            confidence: 0.9,
            reason: "email address, phone number, home address or identity number",
            public_reason: "Remove personal contact details before posting.",
            urgent: false,
            evidence: false,
        });
    } else if contact.handle {
        findings.push(Finding {
            category: ModerationCategory::Doxxing,
            outcome: ModerationOutcome::Review,
            confidence: 0.55,
            reason: "a personal handle needs a moderator's context check",
            public_reason: "This post is being checked by a moderator before it appears.",
            urgent: false,
            evidence: false,
        });
    }

    // Scams and phishing.
    if has_scam(&normalized, &tokens) {
        findings.push(Finding {
            category: ModerationCategory::Scam,
            outcome: ModerationOutcome::Block,
            confidence: 0.9,
            reason: "scam or account-phishing language",
            public_reason: "This post looks like a scam or phishing attempt.",
            urgent: false,
            evidence: false,
        });
    }

    // Links.
    let link = inspect_links(&urls);
    if link.malware {
        findings.push(Finding {
            category: ModerationCategory::MaliciousLink,
            outcome: ModerationOutcome::Block,
            confidence: 0.95,
            reason: "executable or credential-stealing link",
            public_reason: "This post contains a link that isn't allowed.",
            urgent: false,
            evidence: false,
        });
    }
    if link.ip_logger {
        findings.push(Finding {
            category: ModerationCategory::MaliciousLink,
            outcome: ModerationOutcome::Block,
            confidence: 0.95,
            reason: "known IP-logging domain",
            public_reason: "This post contains a link that isn't allowed.",
            urgent: false,
            evidence: false,
        });
    }
    if link.shortener || link.punycode || link.raw_ip {
        findings.push(Finding {
            category: ModerationCategory::MaliciousLink,
            outcome: ModerationOutcome::Review,
            confidence: 0.6,
            reason: "opaque or unusual link destination",
            public_reason: "This post is being checked by a moderator before it appears.",
            urgent: false,
            evidence: false,
        });
    }
    if urls.len() >= 4 {
        findings.push(Finding {
            category: ModerationCategory::Spam,
            outcome: ModerationOutcome::Block,
            confidence: 0.85,
            reason: "four or more links in one post",
            public_reason: "This post looks like spam.",
            urgent: false,
            evidence: false,
        });
    } else if spammy(&original, &tokens) {
        findings.push(Finding {
            category: ModerationCategory::Spam,
            outcome: ModerationOutcome::Review,
            confidence: 0.6,
            reason: "repetitive or promotional text",
            public_reason: "This post is being checked by a moderator before it appears.",
            urgent: false,
            evidence: false,
        });
    }

    // Attachments: hash block list first, then a human review for every image.
    if input.has_image {
        let blocked = input
            .image_hashes
            .iter()
            .any(|h| input.blocked_hashes.iter().any(|b| b.eq_ignore_ascii_case(h)));
        if blocked {
            findings.push(Finding {
                category: ModerationCategory::InappropriateImage,
                outcome: ModerationOutcome::Escalate,
                confidence: 1.0,
                reason: "image hash is on the configured block list",
                public_reason: "This image needs a safety review and has not been published.",
                urgent: true,
                evidence: true,
            });
        } else {
            findings.push(Finding {
                category: ModerationCategory::InappropriateImage,
                outcome: ModerationOutcome::Review,
                confidence: 1.0,
                reason: "all uploaded images are held for human review",
                public_reason: "Your image is being checked by a moderator before it appears.",
                urgent: false,
                evidence: false,
            });
        }
    }

    combine(findings)
}

fn combine(mut findings: Vec<Finding>) -> Verdict {
    if findings.is_empty() {
        return Verdict::default();
    }
    // The most serious outcome, then the heaviest category, then confidence.
    findings.sort_by(|a, b| {
        b.outcome
            .severity()
            .cmp(&a.outcome.severity())
            .then_with(|| b.category.weight().cmp(&a.category.weight()))
            .then_with(|| b.confidence.total_cmp(&a.confidence))
    });
    let urgent = findings.iter().any(|f| f.urgent);
    let evidence_hold = findings.iter().any(|f| f.evidence);
    let mut outcome = findings[0].outcome;
    let mut confidence = findings[0].confidence;
    // A weak block becomes a review unless it is a safety escalation. This is the "ambiguous
    // cases need a person" rule; it never turns a block into publication.
    if outcome == ModerationOutcome::Block && confidence < 0.7 && !urgent {
        outcome = ModerationOutcome::Review;
        confidence = confidence.min(0.65);
    }
    let mut categories = Vec::new();
    let mut reasons = Vec::new();
    let mut public_reason = None;
    for f in &findings {
        if !categories.contains(&f.category) {
            categories.push(f.category);
        }
        if !reasons.iter().any(|r: &String| r == f.reason) {
            reasons.push(f.reason.to_string());
        }
        if public_reason.is_none() && f.outcome.severity() == findings[0].outcome.severity() {
            public_reason = Some(f.public_reason.to_string());
        }
    }
    if public_reason.is_none() {
        public_reason = Some(findings[0].public_reason.to_string());
    }
    Verdict {
        outcome,
        categories,
        confidence,
        reasons,
        public_reason: match outcome {
            ModerationOutcome::Approve => None,
            _ => public_reason,
        },
        urgent,
        evidence_hold,
        // Explicit: automated moderation never restricts an account.
        account_restriction: None::<AccountRestriction>,
    }
}

fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for c in text.chars() {
        let c = match c {
            '0' => 'o',
            '1' | '!' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            '7' => 't',
            '8' => 'b',
            '9' => 'g',
            _ => c,
        };
        if c.is_alphanumeric() {
            for l in c.to_lowercase() {
                out.push(l);
            }
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim().to_string()
}

fn tokens(normalized: &str) -> std::collections::HashSet<&str> {
    normalized.split_whitespace().collect()
}

fn has_phrase(haystack: &str, phrase: &str) -> bool {
    let words: Vec<&str> = haystack.split_whitespace().collect();
    let needle: Vec<&str> = phrase.split_whitespace().collect();
    if needle.is_empty() || needle.len() > words.len() {
        return false;
    }
    words.windows(needle.len()).any(|w| w == needle.as_slice())
}

fn has_strong_minor(lower: &str) -> bool {
    const PHRASES: &[&str] = &[
        "underage",
        "preteen",
        "pre-teen",
        "child porn",
        "child sexual",
        "csam",
        "loli",
        "lolicon",
        "shota",
        "shotacon",
        "middle school",
        "8th grade",
        "9th grade",
        "i am 13",
        "i am 14",
        "i am 15",
        "i am 16",
        "i am 17",
        "i'm 13",
        "i'm 14",
        "i'm 15",
        "i'm 16",
        "i'm 17",
        "im 13",
        "im 14",
        "im 15",
        "im 16",
        "im 17",
        "13 years old",
        "14 years old",
        "15 years old",
        "16 years old",
        "17 years old",
        "13 year old",
        "14 year old",
        "15 year old",
        "16 year old",
        "17 year old",
        "13 yo",
        "14 yo",
        "15 yo",
        "16 yo",
        "17 yo",
        "as a minor",
        "i am a minor",
        "i'm a minor",
    ];
    PHRASES.iter().any(|p| lower.contains(p))
}

fn has_weak_minor(lower: &str) -> bool {
    ["teen", "teenager", "high school", "10th grade", "11th grade", "12th grade"]
        .iter()
        .any(|p| lower.contains(p))
}

fn has_sexual(tokens: &std::collections::HashSet<&str>, normalized: &str) -> bool {
    const WORDS: &[&str] = &[
        "sex",
        "sexual",
        "sexy",
        "porn",
        "porno",
        "pornography",
        "nude",
        "nudes",
        "naked",
        "nsfw",
        "hentai",
        "rule34",
        "onlyfans",
        "horny",
        "fetish",
        "blowjob",
        "handjob",
        "cum",
        "dick",
        "pussy",
        "cock",
        "vagina",
        "anal",
        "orgasm",
        "masturbate",
        "masturbation",
        "erotic",
        "sexting",
        "sext",
    ];
    WORDS.iter().any(|w| tokens.contains(*w))
        || has_phrase(normalized, "send pics")
        || has_phrase(normalized, "trade pics")
}

fn has_strong_sexual(tokens: &std::collections::HashSet<&str>, normalized: &str) -> bool {
    const WORDS: &[&str] = &[
        "porn",
        "porno",
        "pornography",
        "nude",
        "nudes",
        "naked",
        "nsfw",
        "hentai",
        "rule34",
        "onlyfans",
        "blowjob",
        "handjob",
        "cum",
        "dick",
        "pussy",
        "cock",
        "vagina",
        "anal",
        "orgasm",
        "masturbate",
        "masturbation",
        "erotic",
        "sexting",
        "sext",
    ];
    WORDS.iter().any(|w| tokens.contains(*w))
        || has_phrase(normalized, "send nudes")
        || has_phrase(normalized, "trade nudes")
        || has_phrase(normalized, "send pics")
        || has_phrase(normalized, "trade pics")
}

fn has_grooming(tokens: &std::collections::HashSet<&str>, normalized: &str) -> bool {
    const PHRASES: &[&str] = &[
        "dm me",
        "d m me",
        "private chat",
        "privately",
        "in private",
        "snapchat",
        "snap me",
        "add me on snap",
        "add me on discord",
        "discord me",
        "telegram",
        "kik",
        "whatsapp",
        "our secret",
        "keep it secret",
        "dont tell",
        "don't tell",
        "don't tell anyone",
        "dont tell anyone",
        "meet up",
        "meet me",
        "send pics",
        "trade pics",
        "send nudes",
        "trade nudes",
        "how old are you",
        "what's your age",
        "whats your age",
        "asl",
    ];
    PHRASES.iter().any(|p| has_phrase(normalized, p))
        || tokens.contains("secret")
        || tokens.contains("private")
}

fn has_explicit_minor_sexual(normalized: &str) -> bool {
    const PHRASES: &[&str] = &[
        "child porn",
        "child pornography",
        "csam",
        "cp porn",
        "loli porn",
        "lolicon",
        "shota porn",
        "shotacon",
        "underage porn",
        "underage sex",
        "preteen porn",
    ];
    PHRASES.iter().any(|p| has_phrase(normalized, p))
}

fn has_slur(tokens: &std::collections::HashSet<&str>) -> bool {
    // Exact tokens only: "raccoon" and "Scunthorpe" must stay ordinary words.
    const SLURS: &[&str] = &[
        "nigger",
        "niggers",
        "nigga",
        "niggas",
        "faggot",
        "faggots",
        "fag",
        "fags",
        "retard",
        "retards",
        "tranny",
        "trannies",
        "kike",
        "kikes",
        "spic",
        "spics",
        "chink",
        "chinks",
        "wetback",
        "wetbacks",
        "gook",
        "gooks",
        "coon",
        "coons",
        "dyke",
        "dykes",
        "paki",
        "pakis",
        "raghead",
        "ragheads",
        "towelhead",
        "towelheads",
        "shemale",
        "shemales",
        "n1gger",
        "n1gga",
    ];
    SLURS.iter().any(|s| tokens.contains(*s))
}

struct Contact {
    email: bool,
    phone: bool,
    handle: bool,
    identity: bool,
    address: bool,
}

fn has_contact_details(lower: &str, category: Option<Category>) -> Contact {
    let mut c = Contact {
        email: false,
        phone: false,
        handle: false,
        identity: false,
        address: false,
    };
    for token in lower.split_whitespace() {
        let token = token.trim_matches(|ch: char| {
            !ch.is_alphanumeric() && ch != '@' && ch != '.' && ch != '+' && ch != '-' && ch != '_'
        });
        if token.len() >= 6 && token.contains('@') && !token.starts_with('@') {
            let mut parts = token.split('@');
            let local = parts.next().unwrap_or_default();
            let domain = parts.next().unwrap_or_default();
            if !local.is_empty() && domain.contains('.') && !domain.starts_with('.') {
                c.email = true;
            }
        }
        if token.starts_with('@') && token.len() >= 4 && !token[1..].contains('@') {
            c.handle = true;
        }
        if token.contains('#') {
            let mut parts = token.rsplitn(2, '#');
            let tag = parts.next().unwrap_or_default();
            if tag.len() == 4 && tag.chars().all(|ch| ch.is_ascii_digit()) {
                c.handle = true;
            }
        }
    }
    // Phone numbers are often split by spaces: "+1 (555) 123-4567". Count digits across the
    // separators a phone number uses, and reset on a word.
    if category != Some(Category::Servers) {
        let mut digits = 0;
        let mut separators = 0;
        for ch in lower.chars() {
            if ch.is_ascii_digit() {
                digits += 1;
            } else if digits > 0 && matches!(ch, '+' | '-' | '(' | ')' | '.' | ' ') {
                separators += 1;
                if separators > 8 {
                    if digits >= 10 {
                        c.phone = true;
                    }
                    digits = 0;
                    separators = 0;
                }
            } else if digits > 0 {
                if digits >= 10 && separators > 0 {
                    c.phone = true;
                }
                digits = 0;
                separators = 0;
            }
        }
        if digits >= 10 && separators > 0 {
            c.phone = true;
        }
    }
    const IDENTITY: &[&str] = &[
        "social security",
        "ssn",
        "passport number",
        "passport no",
        "credit card number",
        "driver's license",
        "drivers license",
        "national id",
    ];
    c.identity = IDENTITY.iter().any(|p| lower.contains(p));
    const ADDRESS: &[&str] = &[
        "my address is",
        "home address",
        "i live at",
        "my house is at",
        "street address",
        "postcode",
        "zip code",
        "my ip is",
        "ip address is",
        "my coordinates",
    ];
    c.address = ADDRESS.iter().any(|p| lower.contains(p));
    c
}

fn has_scam(normalized: &str, tokens: &std::collections::HashSet<&str>) -> bool {
    const PHRASES: &[&str] = &[
        "free robux",
        "free minecraft account",
        "free minecraft accounts",
        "free nitro",
        "free discord nitro",
        "gift card",
        "gift cards",
        "crypto giveaway",
        "airdrop",
        "double your",
        "investment opportunity",
        "guaranteed profit",
        "verify your account",
        "verify your login",
        "steam login",
        "login to claim",
        "claim your prize",
        "you have won",
        "you won a",
        "western union",
        "send money",
        "seed phrase",
        "wallet connect",
        "connect your wallet",
        "paypal me",
        "cashapp me",
        "buy followers",
        "sell your account",
    ];
    PHRASES.iter().any(|p| has_phrase(normalized, p))
        || (tokens.contains("crypto") && tokens.contains("giveaway"))
        || (tokens.contains("nitro") && tokens.contains("free"))
}

struct Links {
    malware: bool,
    ip_logger: bool,
    shortener: bool,
    punycode: bool,
    raw_ip: bool,
}

fn urls(lower: &str) -> Vec<String> {
    let mut found = Vec::new();
    for raw in lower.split_whitespace() {
        let token = raw.trim_matches(|c: char| {
            matches!(
                c,
                '.' | ',' | '!' | '?' | ';' | ':' | ')' | '(' | ']' | '[' | '"' | '\'' | '<' | '>'
            )
        });
        let starts = token.starts_with("http://")
            || token.starts_with("https://")
            || token.starts_with("www.")
            || token.contains("://")
            || (token.contains('.') && !token.contains('@') && token.len() > 4);
        if starts {
            found.push(token.to_string());
        }
    }
    found
}

fn inspect_links(urls: &[String]) -> Links {
    let mut l = Links {
        malware: false,
        ip_logger: false,
        shortener: false,
        punycode: false,
        raw_ip: false,
    };
    for url in urls {
        let lower = url.to_lowercase();
        if lower.starts_with("javascript:")
            || lower.starts_with("data:")
            || lower.starts_with("file:")
            || lower.starts_with("vbscript:")
        {
            l.malware = true;
        }
        if lower.contains("://") && lower.split("://").nth(1).is_some_and(|rest| rest.contains('@')) {
            l.malware = true;
        }
        for bad in [".exe", ".scr", ".bat", ".cmd", ".msi", ".apk", ".vbs", ".ps1"] {
            if lower.split(['?', '#']).next().is_some_and(|p| p.ends_with(bad)) {
                l.malware = true;
            }
        }
        let host = host(&lower);
        for logger in [
            "grabify.link",
            "iplogger.org",
            "iplogger.com",
            "iplogger.ru",
            "2no.co",
            "yip.su",
            "iplogger.co",
            "blasze.com",
            "whatstheirip.com",
            "ps3cfw.com",
        ] {
            if host == logger || host.ends_with(&format!(".{logger}")) {
                l.ip_logger = true;
            }
        }
        for short in [
            "bit.ly",
            "tinyurl.com",
            "t.co",
            "goo.gl",
            "is.gd",
            "cutt.ly",
            "shorturl.at",
            "rb.gy",
            "ow.ly",
        ] {
            if host == short || host.ends_with(&format!(".{short}")) {
                l.shortener = true;
            }
        }
        if host.contains("xn--") {
            l.punycode = true;
        }
        if is_ip(&host) {
            l.raw_ip = true;
        }
        for lookalike in [
            "discord-nitro",
            "steamcommunlty",
            "steamcommunitiy",
            "steamcommunty",
            "micros0ft",
            "rnicrosoft",
            "paypal-verify",
            "apple-id-verify",
            "free-nitro",
            "gift-nitro",
            "login-verify",
            "secure-verify",
        ] {
            if host.contains(lookalike) {
                l.malware = true;
            }
        }
        // A .jar is how mods ship, so it is reviewed rather than refused.
        if lower.split(['?', '#']).next().is_some_and(|p| p.ends_with(".jar")) {
            l.shortener = true;
        }
    }
    l
}

fn host(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let rest = rest.split('/').next().unwrap_or(rest);
    let rest = rest.split('@').next_back().unwrap_or(rest);
    rest.split(':').next().unwrap_or(rest).to_string()
}

fn is_ip(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    host.parse::<std::net::Ipv6Addr>().is_ok()
}

fn spammy(original: &str, tokens: &std::collections::HashSet<&str>) -> bool {
    let letters: Vec<char> = original.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() >= 24 {
        let caps = letters.iter().filter(|c| c.is_uppercase()).count();
        if caps * 100 / letters.len() >= 70 {
            return true;
        }
    }
    let mut run = 1;
    let mut last = None;
    for c in original.chars() {
        if Some(c) == last {
            run += 1;
            if run >= 8 && c.is_alphabetic() {
                return true;
            }
        } else {
            run = 1;
            last = Some(c);
        }
    }
    let mut counts = std::collections::HashMap::new();
    for token in tokens {
        *counts.entry(*token).or_insert(0usize) += 1;
    }
    counts.values().any(|&n| n >= 6)
        || ["buy now", "subscribe", "follow me", "check my channel", "promo code"]
            .iter()
            .any(|p| has_phrase(&normalize(original), p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(title: &str, body: &str) -> Verdict {
        classify(&ModerationInput::text(title, body))
    }

    #[test]
    fn ordinary_posts_are_approved() {
        let v = decision("What are you building?", "I am making a lighthouse. Any block ideas?");
        assert_eq!(v.outcome, ModerationOutcome::Approve);
        assert!(v.categories.is_empty());
        assert!(v.account_restriction.is_none());
    }

    #[test]
    fn child_safety_language_escalates_and_never_auto_restricts() {
        let v = decision("hey", "im 14 and horny, dm me on snapchat");
        assert_eq!(v.outcome, ModerationOutcome::Escalate);
        assert!(v.categories.contains(&ModerationCategory::Csam));
        assert!(v.urgent && v.evidence_hold);
        assert!(v.account_restriction.is_none());
        assert!(!v.reasons.iter().any(|r| r.contains("14")));
    }

    #[test]
    fn explicit_sexual_content_is_blocked() {
        let v = decision("look", "free onlyfans nudes here");
        assert_eq!(v.outcome, ModerationOutcome::Block);
        assert!(v.categories.contains(&ModerationCategory::SexualContent));
        assert!(v.account_restriction.is_none());
    }

    #[test]
    fn ambiguous_sexual_language_is_reviewed() {
        let v = decision("question", "how does sex education work in your country?");
        assert_eq!(v.outcome, ModerationOutcome::Review);
    }

    #[test]
    fn threats_escalate() {
        let v = decision("re", "i will find you and hurt you");
        assert_eq!(v.outcome, ModerationOutcome::Escalate);
        assert!(v.categories.contains(&ModerationCategory::Threats));
        assert!(v.urgent);
    }

    #[test]
    fn slurs_are_blocked_but_ordinary_words_pass() {
        let v = decision("hi", "you are a faggot");
        assert_eq!(v.outcome, ModerationOutcome::Block);
        assert!(v.categories.contains(&ModerationCategory::HateSpeech));
        let ok = decision("look", "a raccoon in a cocoon near Scunthorpe");
        assert_eq!(ok.outcome, ModerationOutcome::Approve);
    }

    #[test]
    fn contact_details_are_blocked() {
        for text in [
            "mail me at alice@example.com",
            "call +1 (555) 123-4567",
            "my address is 12 Main Street",
            "my ssn is 123-45-6789",
        ] {
            let v = decision("contact", text);
            assert_eq!(v.outcome, ModerationOutcome::Block, "{text}");
            assert!(v.categories.contains(&ModerationCategory::Doxxing), "{text}");
        }
    }

    #[test]
    fn scams_and_ip_loggers_are_blocked() {
        let scam = decision("free", "free minecraft account, verify your account here");
        assert_eq!(scam.outcome, ModerationOutcome::Block);
        assert!(scam.categories.contains(&ModerationCategory::Scam));
        let logger = decision("link", "see https://grabify.link/abc");
        assert_eq!(logger.outcome, ModerationOutcome::Block);
        assert!(logger.categories.contains(&ModerationCategory::MaliciousLink));
    }

    #[test]
    fn shorteners_are_reviewed() {
        let v = decision("link", "my mod is at https://bit.ly/abc");
        assert_eq!(v.outcome, ModerationOutcome::Review);
        assert!(v.categories.contains(&ModerationCategory::MaliciousLink));
    }

    #[test]
    fn spam_and_impersonation_are_held() {
        let spam = decision("BUY NOW", "BUY NOW BUY NOW BUY NOW BUY NOW BUY NOW BUY NOW");
        assert!(matches!(spam.outcome, ModerationOutcome::Review | ModerationOutcome::Block));
        let v = classify(&ModerationInput {
            title: "news",
            body: "hello",
            category: Some(Category::Announcements),
            author_name: "player",
            author_role: Role::User,
            has_image: false,
            image_hashes: &[],
            blocked_hashes: &[],
        });
        assert_eq!(v.outcome, ModerationOutcome::Block);
        assert!(v.categories.contains(&ModerationCategory::Impersonation));
    }

    #[test]
    fn images_are_held_and_blocked_hashes_escalate() {
        let hash = "a".repeat(64);
        let v = classify(&ModerationInput {
            title: "screenshot",
            body: "my base",
            category: Some(Category::Showcases),
            author_name: "player",
            author_role: Role::User,
            has_image: true,
            image_hashes: std::slice::from_ref(&hash),
            blocked_hashes: &[],
        });
        assert_eq!(v.outcome, ModerationOutcome::Review);
        let blocked = classify(&ModerationInput {
            title: "screenshot",
            body: "my base",
            category: Some(Category::Showcases),
            author_name: "player",
            author_role: Role::User,
            has_image: true,
            image_hashes: std::slice::from_ref(&hash),
            blocked_hashes: std::slice::from_ref(&hash),
        });
        assert_eq!(blocked.outcome, ModerationOutcome::Escalate);
        assert!(blocked.urgent && blocked.evidence_hold);
    }

    #[test]
    fn server_addresses_are_not_phone_numbers() {
        let v = classify(&ModerationInput {
            title: "server",
            body: "play.example.net:25565",
            category: Some(Category::Servers),
            author_name: "player",
            author_role: Role::User,
            has_image: false,
            image_hashes: &[],
            blocked_hashes: &[],
        });
        assert_eq!(v.outcome, ModerationOutcome::Approve);
    }
}
