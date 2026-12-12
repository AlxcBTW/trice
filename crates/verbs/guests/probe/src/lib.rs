//! Not a verb: it tries what a verb must not manage, so the tests can see
//! the sandbox hold. Its contract grants opening links, and fetching from
//! example.com and nowhere else.

wit_bindgen::generate!({ world: "verb", path: "../../wit" });

use trice::verb::{desktop, web};

struct Probe;

impl Guest for Probe {
    fn run(input: String) -> Result<String, String> {
        // Any address: the host must fetch only from example.com.
        if let Some(url) = input.trim_matches('"').strip_prefix("fetch ") {
            return web::fetch(url);
        }
        match input.as_str() {
            // Undeclared permission: the host must refuse.
            "\"open-app\"" => desktop::open_app("Calculator"),
            // A runaway verb must not open link after link.
            "\"flood\"" => (0..100)
                .map(|_| desktop::open_link("https://example.com"))
                .collect::<Result<Vec<()>, String>>()
                .map(|opened| format!("opened {}", opened.len())),
            // WASI is not linked, so reading the environment traps.
            "\"environment\"" => Ok(std::env::vars().map(|(k, _)| k).collect()),
            "\"file\"" => std::fs::read_to_string("C:/Windows/win.ini").map_err(|e| e.to_string()),
            // Endless work must run out of fuel.
            "\"spin\"" => {
                let mut n = 0u64;
                loop {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
            }
            // A huge allocation must hit the memory limit.
            "\"hoard\"" => Ok(vec![1u8; 1 << 30]
                .iter()
                .map(|&b| b as usize)
                .sum::<usize>()
                .to_string()),
            "\"panic\"" => panic!("on purpose"),
            other => Ok(format!("echo {other}")),
        }
    }
}

export!(Probe);
