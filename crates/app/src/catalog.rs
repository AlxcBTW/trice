//! A short list of well-known MCP servers, so `trice add linear` needs
//! no address (ADR 0027). Each address and way of signing in is from the
//! vendor's own documentation, read on 2026-12-12; a server that is not
//! confirmed there is not here.

/// How a server lets the user in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Only a browser sign-in.
    Browser,
    /// A browser sign-in, or an access token the vendor documents
    /// (`trice add NAME --token`).
    Either,
}

/// One well-known server.
#[derive(Debug)]
pub struct Known {
    /// What `trice add` is given.
    pub key: &'static str,
    /// What it is called to the user.
    pub title: &'static str,
    /// Its Streamable HTTP address.
    pub url: &'static str,
    /// How it signs in.
    pub way: Way,
    /// What the user should know before adding it.
    pub note: &'static str,
}

/// The servers Trice knows by name.
pub const KNOWN: [Known; 8] = [
    Known {
        key: "linear",
        title: "Linear",
        url: "https://mcp.linear.app/mcp",
        way: Way::Either,
        note: "Sign in through the browser; an API key also works with --token.",
    },
    Known {
        key: "github",
        title: "GitHub",
        url: "https://api.githubcopilot.com/mcp/",
        way: Way::Either,
        note: "Sign in through the browser; a personal access token also works with --token. \
               Organizations can restrict both.",
    },
    Known {
        key: "stripe",
        title: "Stripe",
        url: "https://mcp.stripe.com",
        way: Way::Either,
        note: "Sign in through the browser; an agent API key also works with --token. \
               An admin must allow MCP access for the account.",
    },
    Known {
        key: "atlassian",
        title: "Atlassian (Jira and Confluence)",
        url: "https://mcp.atlassian.com/v2/mcp",
        way: Way::Browser,
        note: "Sign in through the browser.",
    },
    Known {
        key: "zapier",
        title: "Zapier",
        url: "https://mcp.zapier.com/api/v1/connect",
        way: Way::Either,
        note: "Sign in through the browser; a connection token also works with --token. \
               The actions you set up at mcp.zapier.com become the verbs.",
    },
    Known {
        key: "notion",
        title: "Notion",
        url: "https://mcp.notion.com/mcp",
        way: Way::Either,
        note: "Sign in through the browser; a workspace owner can make an MCP token for --token.",
    },
    Known {
        key: "sentry",
        title: "Sentry",
        url: "https://mcp.sentry.dev/mcp",
        way: Way::Browser,
        note: "Sign in through the browser.",
    },
    Known {
        key: "supabase",
        title: "Supabase",
        url: "https://mcp.supabase.com/mcp",
        way: Way::Either,
        note: "Sign in through the browser; a personal access token also works with --token.",
    },
];

/// The server called `word`, ignoring case.
pub fn find(word: &str) -> Option<&'static Known> {
    KNOWN
        .iter()
        .find(|known| known.key.eq_ignore_ascii_case(word))
}

/// What `trice add` says to a word it does not know.
pub fn unknown(word: &str) -> String {
    let mut lines = vec![format!(
        "{word:?} is neither an address nor a server Trice knows. It knows:"
    )];
    for known in &KNOWN {
        lines.push(format!("  {:<10} {}", known.key, known.title));
    }
    lines.push("Any other remote server: trice add https://ADDRESS [NAME]".into());
    lines.push("A program on this computer: trice add --command \"PROGRAM ARGS\" NAME".into());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use trice_verbs::mcp;

    use super::*;

    #[test]
    fn every_entry_has_an_address_trice_reaches_and_a_name_it_can_keep() {
        let mut seen = Vec::new();
        for known in &KNOWN {
            mcp::host_of(known.url).unwrap();
            assert_eq!(mcp::server_name(known.key).as_deref(), Some(known.key));
            assert!(!seen.contains(&known.key));
            seen.push(known.key);
        }
        assert_eq!(KNOWN.len(), 8);
    }

    #[test]
    fn a_word_is_found_in_any_case_and_an_unknown_one_says_what_is_known() {
        assert_eq!(find("Linear").unwrap().url, "https://mcp.linear.app/mcp");
        assert!(find("nope").is_none());
        let said = unknown("nope");
        assert!(said.contains("\"nope\""));
        for known in &KNOWN {
            assert!(said.contains(known.key), "{said}");
        }
        assert!(said.contains("--command"));
    }
}
