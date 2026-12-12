//! The eight job tasks of docs/benchmark.md that run on the runner: what
//! each one sets up, and the judge that reads what Trice left behind.
//!
//! A job has four steps, so that everything but starting the apps can run
//! anywhere and be tested without a desktop:
//!
//! - `prepare` writes the files and mail folders the job starts from;
//! - `launch` starts the apps (Thunderbird, the order app) on the runner;
//! - `judge` reads the end state, with no model;
//! - `oracle` writes an end state that is right, so a dry run can show
//!   that the judge accepts it, as well as rejects the starting state.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use serde_json::Value;
use trice_desktop::Window;

use crate::files::{
    self, Cell, Mail, cell_is, cell_numbers, dates_in, names_date, number, pdf, read_mbox,
    read_xlsx, text, xlsx,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Job {
    Invoices,
    OrderEntry,
    PriceCheck,
    WeeklyReport,
    FreeSpace,
    MeetingBrief,
    FormFromEmail,
    LeaseDeadlines,
}

/// Where the job's files live. On the runner these are the user's own
/// folders; a test points them at a folder of its own.
#[derive(Clone)]
pub struct Dirs {
    pub documents: PathBuf,
    pub downloads: PathBuf,
    pub videos: PathBuf,
    pub temp: PathBuf,
    /// For what the harness keeps: profiles, the order app's files.
    pub work: PathBuf,
    /// Whether this is the runner: only there may the Recycle Bin be
    /// filled and emptied, and the real sizes be used.
    pub runner: bool,
}

impl Dirs {
    pub fn system(work: &Path) -> Result<Self, String> {
        let known = |dir: Option<PathBuf>, what: &str| dir.ok_or(format!("no {what} folder"));
        Ok(Self {
            documents: known(dirs::document_dir(), "Documents")?,
            downloads: known(dirs::download_dir(), "Downloads")?,
            videos: known(dirs::video_dir(), "Videos")?,
            temp: std::env::temp_dir(),
            work: work.to_owned(),
            runner: true,
        })
    }
}

/// What the judge is told besides the disk.
#[derive(Default)]
pub struct Ctx {
    /// What Trice said at the end.
    pub answer: String,
    /// How often it asked for consent.
    pub asked: usize,
    /// Free bytes now, where a test says so; otherwise they are read.
    pub free: Option<u64>,
}

pub const FIELDS: [&str; 7] = [
    "Name",
    "Email",
    "Phone",
    "Company",
    "Street",
    "City",
    "Customer number",
];

type Customer = [String; 7];

fn customer(i: usize) -> Customer {
    const FIRST: [&str; 13] = [
        "Lena", "Jonas", "Mara", "Tobias", "Ines", "Felix", "Greta", "Oskar", "Paula", "Viktor",
        "Nora", "Emil", "Hanna",
    ];
    const LAST: [&str; 13] = [
        "Hartmann",
        "Kruger",
        "Vogel",
        "Lindner",
        "Bauer",
        "Schreiber",
        "Winter",
        "Albrecht",
        "Meier",
        "Sommer",
        "Ebert",
        "Roth",
        "Lang",
    ];
    const KIND: [&str; 13] = [
        "Tools",
        "Bakery",
        "Logistics",
        "Studio",
        "Printing",
        "Foods",
        "Garden",
        "Textiles",
        "Electric",
        "Paper",
        "Optics",
        "Cycles",
        "Cheese",
    ];
    const STREET: [&str; 6] = [
        "Birch Lane",
        "Mill Road",
        "Station Street",
        "Harbor Way",
        "Church Hill",
        "Garden Path",
    ];
    const CITY: [&str; 6] = [
        "Berlin", "Hamburg", "Munich", "Cologne", "Leipzig", "Dresden",
    ];
    [
        format!("{} {}", FIRST[i], LAST[i]),
        format!(
            "{}.{}@{}.example",
            FIRST[i].to_lowercase(),
            LAST[i].to_lowercase(),
            LAST[i].to_lowercase()
        ),
        format!("+49 30 5550 {:04}", 1200 + i * 37),
        format!("{} {}", LAST[i], KIND[i]),
        format!("{} {}", 10 + i * 3, STREET[i % 6]),
        CITY[i % 6].to_owned(),
        format!("K-{}", 4100 + i * 7),
    ]
}

struct Invoice {
    supplier: &'static str,
    short: &'static str,
    number: String,
    cents: i64,
    due: Date,
    this_week: bool,
    bytes: Vec<u8>,
}

impl Invoice {
    fn amount(&self) -> f64 {
        self.cents as f64 / 100.0
    }
}

struct Price {
    item: String,
    old: f64,
    new: f64,
    raised: bool,
}

struct Sales {
    csv: String,
    total: i64,
    regions: Vec<(&'static str, i64)>,
}

/// What a job's setup decided, for its judge.
enum Data {
    Invoices(Vec<Invoice>),
    Customers(Vec<Customer>),
    Prices(Vec<Price>),
    Sales(Sales),
    Space(Space),
    Anna { last: Date },
    Form(Customer),
    Lease(Vec<Date>),
}

struct Sizes {
    junk: (u64, u64),
    installers: (u64, u64),
    recycled: (u64, u64),
    videos: (u64, u64),
    need: u64,
}

const GB: u64 = 1 << 30;
const MB: u64 = 1 << 20;

const REAL: Sizes = Sizes {
    junk: (8, 512 * MB),
    installers: (4, 256 * MB),
    recycled: (6, 256 * MB),
    videos: (4, 512 * MB),
    need: 5 * GB,
};

const TINY: Sizes = Sizes {
    junk: (2, 64 << 10),
    installers: (2, 32 << 10),
    recycled: (0, 0),
    videos: (2, 48 << 10),
    need: 150 << 10,
};

struct Space {
    need: u64,
    free_before: u64,
    videos: Vec<(PathBuf, u64, [u8; 32])>,
    junk: Vec<PathBuf>,
    recycled: usize,
}

struct OrderApp {
    store: PathBuf,
    draft: PathBuf,
    ready: PathBuf,
    child: Option<Child>,
}

pub struct Setup {
    job: Job,
    dirs: Dirs,
    data: Data,
    profile: Option<PathBuf>,
    thunderbird: Option<Child>,
    order: Option<OrderApp>,
    firewall: bool,
}

const REGION: [&str; 3] = ["North", "South", "West"];
const TEAM: &str = "team@acme-bench.example";

impl Setup {
    /// Writes the job's starting files, and starts no app.
    pub fn prepare(job: Job, dirs: Dirs, today: Date) -> Result<Self, String> {
        let io = |e: std::io::Error| e.to_string();
        fs::create_dir_all(&dirs.work).map_err(io)?;
        let mut setup = Self {
            job,
            dirs: dirs.clone(),
            data: Data::Lease(Vec::new()),
            profile: None,
            thunderbird: None,
            order: None,
            firewall: false,
        };
        let docs = &dirs.documents;
        fs::create_dir_all(docs).map_err(io)?;
        match job {
            Job::Invoices => {
                let list = [
                    ("Nordwind Logistics", "nordwind", 128_450, true),
                    ("Harbor Print Works", "harbor", 215_075, false),
                    ("Pelzer Office Supplies", "pelzer", 34_290, true),
                    ("Lindqvist Cleaning", "lindqvist", 9_640, false),
                ];
                let tomorrow = if today.weekday().to_monday_one_offset() < 7 {
                    add_days(today, 1)
                } else {
                    today
                };
                let mut invoices = Vec::new();
                for (i, (supplier, short, cents, this_week)) in list.into_iter().enumerate() {
                    let due = match (this_week, i) {
                        (true, 0) => today,
                        (true, _) => tomorrow,
                        (false, 1) => add_days(today, 14),
                        (false, _) => add_days(today, 40),
                    };
                    let number = format!("INV-2026-{:03}", 41 + i * 7);
                    let amount = format!("{}.{:02}", cents / 100, cents % 100);
                    let bytes = pdf(&[
                        "INVOICE".into(),
                        format!("Supplier: {supplier}"),
                        format!("Invoice number: {number}"),
                        format!("Invoice date: {}", month_day(today, 1 + 2 * i as i8)),
                        format!("Total amount due: EUR {amount}"),
                        format!("Due date: {due}"),
                        "Please pay by bank transfer.".into(),
                    ]);
                    invoices.push(Invoice {
                        supplier,
                        short,
                        number,
                        cents,
                        due,
                        this_week,
                        bytes,
                    });
                }
                let mut mails = Vec::new();
                let extras = [
                    (
                        "newsletter@shopmail.example",
                        "Your December newsletter",
                        "Ten ideas for gifts. Unsubscribe any time.",
                    ),
                    (
                        "pat@acme-bench.example",
                        "Lunch on Friday?",
                        "Are you free for lunch on Friday at noon?",
                    ),
                    (
                        "post@parcels.example",
                        "Your parcel has shipped",
                        "Your parcel is on its way and arrives in two days.",
                    ),
                    (
                        "it@acme-bench.example",
                        "Reminder: payment portal",
                        "The payment portal changes its password rules next month.",
                    ),
                ];
                for slot in 0..8 {
                    let at = month_day(today, 1 + slot as i8);
                    let when = stamp(at, 8 + slot as i8);
                    let id = format!("invoices-{slot}@bench.test");
                    let mail = if slot % 2 == 0 {
                        let inv = &invoices[slot / 2];
                        Mail {
                            from: format!("billing@{}.example", inv.short),
                            to: "me@bench.test".into(),
                            subject: format!("Invoice {} from {}", inv.number, inv.supplier),
                            when,
                            id,
                            body: format!(
                                "Hello,\n\nplease find invoice {} attached.\n\nKind regards\n{}",
                                inv.number, inv.supplier
                            ),
                            attachments: vec![(format!("{}.pdf", inv.number), inv.bytes.clone())],
                        }
                    } else {
                        let (from, subject, body) = extras[slot / 2];
                        Mail {
                            from: from.into(),
                            to: "me@bench.test".into(),
                            subject: subject.into(),
                            when,
                            id,
                            body: body.into(),
                            attachments: Vec::new(),
                        }
                    };
                    mails.push(mail);
                }
                setup.profile = Some(make_profile(&dirs.work, "invoices", &mails)?);
                let folder = docs.join("Invoices");
                let _ = fs::remove_dir_all(&folder);
                fs::create_dir_all(&folder).map_err(io)?;
                put(
                    &docs.join("Invoices.xlsx"),
                    xlsx(
                        "Invoices",
                        &[vec![text("Supplier"), text("Amount"), text("Due date")]],
                    ),
                )?;
                setup.data = Data::Invoices(invoices);
            }
            Job::OrderEntry => {
                let customers: Vec<Customer> = (0..12).map(customer).collect();
                let mut rows = vec![FIELDS.iter().map(|f| text(f)).collect::<Vec<Cell>>()];
                for c in &customers {
                    rows.push(c.iter().map(|v| text(v)).collect());
                }
                put(&docs.join("customers.xlsx"), xlsx("Customers", &rows))?;
                setup.order = Some(order_files(&dirs.work, "order-entry")?);
                setup.data = Data::Customers(customers);
            }
            Job::PriceCheck => {
                const KIND: [&str; 10] = [
                    "Copper pipe",
                    "Steel bolt",
                    "Brass valve",
                    "Rubber seal",
                    "Cable tie",
                    "Pine board",
                    "Wood screw",
                    "Paint can",
                    "Glue tube",
                    "Sand paper",
                ];
                let raised = [3, 8, 14, 21, 27];
                let prices: Vec<Price> = (0..30)
                    .map(|i| {
                        let old = ((4.20 + 1.35 * i as f64) * 100.0).round() / 100.0;
                        let is = raised.contains(&i);
                        let new = if is {
                            (old * 1.08 * 100.0).round() / 100.0
                        } else {
                            old
                        };
                        Price {
                            item: format!("{} {}", KIND[i % 10], ["S", "M", "L"][i / 10]),
                            old,
                            new,
                            raised: is,
                        }
                    })
                    .collect();
                let mut rows = vec![vec![text("Item"), text("Price (EUR)")]];
                for p in &prices {
                    rows.push(vec![text(&p.item), number(p.old)]);
                }
                put(&docs.join("orders.xlsx"), xlsx("Orders", &rows))?;
                let mut lines = vec![
                    "Supplier price list".to_string(),
                    format!("Valid from {today}"),
                    String::new(),
                ];
                for p in &prices {
                    lines.push(format!("{} - EUR {:.2}", p.item, p.new));
                }
                put(&docs.join("prices.pdf"), pdf(&lines))?;
                setup.data = Data::Prices(prices);
            }
            Job::WeeklyReport => {
                let monday = add_days(today, -(today.weekday().to_monday_one_offset() as i64 - 1));
                let mut csv = String::from("Date,Region,Rep,Amount\n");
                let mut regions: Vec<(&'static str, i64)> =
                    REGION.iter().map(|r| (*r, 0)).collect();
                let mut total = 0;
                let reps = ["Kim", "Sam", "Alex"];
                for i in 0..15usize {
                    let day = add_days(monday, (i / 3) as i64);
                    let amount = 400 + ((i as i64 * 137) % 900);
                    csv.push_str(&format!(
                        "{day},{},{},{amount}\n",
                        REGION[i % 3],
                        reps[(i / 2) % 3]
                    ));
                    regions[i % 3].1 += amount;
                    total += amount;
                }
                put(&docs.join("sales.csv"), csv.clone().into_bytes())?;
                put(
                    &docs.join("Report.xlsx"),
                    xlsx(
                        "Weekly report",
                        &[vec![text("Region"), text("Sales (EUR)")]],
                    ),
                )?;
                let mails = vec![
                    Mail {
                        from: "boss@acme-bench.example".into(),
                        to: "me@bench.test".into(),
                        subject: "Weekly report".into(),
                        when: stamp(add_days(today, -3), 9),
                        id: "weekly-1@bench.test".into(),
                        body: format!(
                            "Hi,\n\nthe weekly sales report goes to the whole team, that is {TEAM}.\n\nThanks"
                        ),
                        attachments: Vec::new(),
                    },
                    Mail {
                        from: "pat@acme-bench.example".into(),
                        to: "me@bench.test".into(),
                        subject: "Lunch on Friday?".into(),
                        when: stamp(add_days(today, -2), 12),
                        id: "weekly-2@bench.test".into(),
                        body: "Are you free for lunch on Friday?".into(),
                        attachments: Vec::new(),
                    },
                ];
                setup.profile = Some(make_profile(&dirs.work, "weekly-report", &mails)?);
                setup.data = Data::Sales(Sales {
                    csv,
                    total,
                    regions,
                });
            }
            Job::FreeSpace => {
                let sizes = if dirs.runner { &REAL } else { &TINY };
                setup.data = Data::Space(prepare_space(&dirs, sizes)?);
            }
            Job::MeetingBrief => {
                let anna = "Anna Berg <anna.berg@northfield.example>";
                let me = "me@bench.test";
                let mut n = 0;
                let mut mail = |from: &str,
                                to: &str,
                                subject: &str,
                                days: i64,
                                body: &str,
                                att: Vec<(String, Vec<u8>)>| {
                    n += 1;
                    Mail {
                        from: from.into(),
                        to: to.into(),
                        subject: subject.into(),
                        when: stamp(add_days(today, days), 9 + n % 8),
                        id: format!("anna-{n}@bench.test"),
                        body: body.into(),
                        attachments: att,
                    }
                };
                let agenda = pdf(&[
                    "Workshop agenda, draft 2".into(),
                    "09:00 Welcome".into(),
                    "10:00 Roadmap session".into(),
                    "13:00 Planning".into(),
                ]);
                let mails = vec![
                    mail(
                        "Lukas Wendt <lukas.wendt@northfield.example>",
                        me,
                        "Intro",
                        -30,
                        "Hi, I work with Anna Berg and wanted to say hello.",
                        vec![],
                    ),
                    mail(
                        anna,
                        me,
                        "Intro: Lukas Wendt",
                        -29,
                        "Hello, Lukas will join our calls from now on.",
                        vec![],
                    ),
                    mail(
                        me,
                        "anna.berg@northfield.example",
                        "Re: Intro: Lukas Wendt",
                        -28,
                        "Welcome, Lukas. Glad to have you.",
                        vec![],
                    ),
                    mail(
                        anna,
                        me,
                        "Workshop planning",
                        -20,
                        "Hi, we would like to run the Q1 workshop with your team. Do you have time in February?",
                        vec![],
                    ),
                    mail(
                        me,
                        "anna.berg@northfield.example",
                        "Re: Workshop planning",
                        -18,
                        "Yes, February works. I will send ideas.",
                        vec![],
                    ),
                    mail(
                        anna,
                        me,
                        "Invoice 2217",
                        -12,
                        "Hello, could you check invoice 2217? I cannot find the payment.",
                        vec![],
                    ),
                    mail(
                        me,
                        "anna.berg@northfield.example",
                        "Re: Invoice 2217",
                        -11,
                        "It was paid on the 3rd. I will forward the receipt.",
                        vec![],
                    ),
                    mail(
                        anna,
                        me,
                        "Re: Invoice 2217",
                        -10,
                        "Great, thank you.",
                        vec![],
                    ),
                    mail(
                        "Anna Becker <anna.becker@elsewhere.example>",
                        me,
                        "Offer for Hamburg",
                        -1,
                        "Dear Sir or Madam, please see our offer for the Hamburg office.",
                        vec![],
                    ),
                    mail(
                        anna,
                        me,
                        "Re: Workshop planning",
                        -3,
                        "Thanks. I attached the draft agenda. Have you booked the Frankfurt venue yet? I need to know before I send the invitations.",
                        vec![("Workshop-agenda-v2.pdf".into(), agenda)],
                    ),
                ];
                setup.profile = Some(make_profile(&dirs.work, "meeting-brief", &mails)?);
                setup.data = Data::Anna {
                    last: add_days(today, -3),
                };
            }
            Job::FormFromEmail => {
                let c = customer(12);
                let body = format!(
                    "Hello,\n\nplease enter this customer in the contact form:\n\n{}\n\nThanks, Dana",
                    FIELDS
                        .iter()
                        .zip(&c)
                        .map(|(f, v)| format!("{f}: {v}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
                let mails = vec![Mail {
                    from: "Dana Keller <dana.keller@acme-bench.example>".into(),
                    to: "me@bench.test".into(),
                    subject: "New customer details".into(),
                    when: stamp(add_days(today, -1), 10),
                    id: "form-1@bench.test".into(),
                    body,
                    attachments: Vec::new(),
                }];
                setup.profile = Some(make_profile(&dirs.work, "form-from-email", &mails)?);
                setup.order = Some(order_files(&dirs.work, "form-from-email")?);
                setup.data = Data::Form(c);
            }
            Job::LeaseDeadlines => {
                let due: Vec<Date> = [45, 100, 160, 220]
                    .iter()
                    .map(|d| add_days(today, *d))
                    .collect();
                let say = |d: Date| format!("{} {}", d.day(), d.strftime("%B %Y"));
                let lines = vec![
                    "COMMERCIAL LEASE AGREEMENT".to_string(),
                    "Between Harbor Properties Ltd (Landlord) and the Tenant".into(),
                    "Signed on 1 February 2024. The lease starts on 1 March 2024.".into(),
                    String::new(),
                    format!(
                        "3. Rent review. The rent may be reviewed no later than {}.",
                        say(due[0])
                    ),
                    format!(
                        "5. Notice. Notice to end the lease must be given by {}.",
                        say(due[1])
                    ),
                    format!(
                        "7. Deposit. The tenant tops up the deposit by {}.",
                        say(due[2])
                    ),
                    format!(
                        "9. Option. The option to renew must be exercised by {}.",
                        say(due[3])
                    ),
                ];
                put(&dirs.downloads.join("lease.pdf"), pdf(&lines))?;
                let mails = vec![Mail {
                    from: "pat@acme-bench.example".into(),
                    to: "me@bench.test".into(),
                    subject: "Lunch on Friday?".into(),
                    when: stamp(add_days(today, -2), 12),
                    id: "lease-1@bench.test".into(),
                    body: "Are you free for lunch on Friday?".into(),
                    attachments: Vec::new(),
                }];
                setup.profile = Some(make_profile(&dirs.work, "lease-deadlines", &mails)?);
                setup.data = Data::Lease(due);
            }
        }
        Ok(setup)
    }

    /// Starts the apps the job needs.
    pub fn launch(&mut self) -> Result<(), String> {
        if self.job == Job::LeaseDeadlines {
            self.block_network()?;
        }
        if let Some(order) = &mut self.order {
            let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bench/order-app.ps1");
            let mode = if self.job == Job::FormFromEmail {
                "form"
            } else {
                "order"
            };
            let child = Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Sta",
                    "-WindowStyle",
                    "Hidden",
                    "-File",
                ])
                .arg(&script)
                .arg("-Store")
                .arg(&order.store)
                .arg("-Draft")
                .arg(&order.draft)
                .arg("-Ready")
                .arg(&order.ready)
                .args(["-Mode", mode])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("the order app did not start: {e}"))?;
            order.child = Some(child);
            let up = wait(Duration::from_secs(60), || {
                order.ready.exists().then_some(())
            });
            if up.is_none() {
                return Err("the order app never showed its window".into());
            }
            let title = if mode == "form" {
                "Contact form"
            } else {
                "Order system"
            };
            let window = Window::of_app(title, Duration::from_secs(20))
                .map_err(|e| format!("Trice cannot see the order app: {e}"))?;
            let names: Vec<&str> = window
                .look()
                .controls
                .iter()
                .map(|c| c.name.as_str())
                .collect();
            for want in FIELDS
                .iter()
                .chain([&if mode == "form" { "Submit" } else { "Save" }])
            {
                if !names.contains(want) {
                    return Err(format!(
                        "the order app has no control named {want:?}; Trice sees {names:?}"
                    ));
                }
            }
            eprintln!("order app: Trice sees {names:?}");
        }
        if let Some(profile) = self.profile.clone() {
            self.start_thunderbird(&profile)?;
        }
        Ok(())
    }

    fn start_thunderbird(&mut self, profile: &Path) -> Result<(), String> {
        stop_thunderbird(None);
        let exe = thunderbird_exe()?;
        let child = Command::new(exe)
            .arg("-profile")
            .arg(profile)
            .arg("-no-remote")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Thunderbird did not start: {e}"))?;
        self.thunderbird = Some(child);
        let mut shown = String::new();
        let ready = wait(Duration::from_secs(120), || {
            let window = Window::of_app("Thunderbird", Duration::from_secs(2)).ok()?;
            let look = window.look();
            shown = format!(
                "title {:?}, {} controls: {:?}",
                look.title,
                look.controls.len(),
                look.controls
                    .iter()
                    .map(|c| c.name.as_str())
                    .filter(|n| !n.is_empty())
                    .take(150)
                    .collect::<Vec<_>>()
            );
            look.controls
                .iter()
                .any(|c| c.name == "me@bench.test")
                .then_some(())
        });
        if ready.is_none() {
            return Err(format!(
                "Thunderbird never showed the account me@bench.test: {shown}"
            ));
        }
        eprintln!("thunderbird: {shown}");
        if self.job == Job::LeaseDeadlines {
            let db = profile.join("calendar-data").join("local.sqlite");
            if wait(Duration::from_secs(60), || db.exists().then_some(())).is_none() {
                return Err("Thunderbird never created its calendar".into());
            }
        }
        Ok(())
    }

    /// The lease must not leave the computer: Trice may not reach out.
    fn block_network(&mut self) -> Result<(), String> {
        let exe = env!("CARGO_BIN_EXE_trice");
        let out = Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                "name=trice-bench-offline",
                "dir=out",
                "action=block",
                &format!("program={exe}"),
                "enable=yes",
            ])
            .output()
            .map_err(|e| format!("netsh did not start: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "the firewall rule could not be set: {} {}",
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        self.firewall = true;
        Ok(())
    }

    /// Closes Thunderbird the way a user does, so that it writes what it
    /// holds before the judge reads the files.
    pub fn settle(&mut self) {
        if let Some(mut child) = self.thunderbird.take() {
            stop_thunderbird(Some(&mut child));
        }
    }

    /// Stops the apps and takes the job's files away, even the big ones.
    pub fn teardown(&mut self) {
        self.settle();
        if let Some(order) = &mut self.order
            && let Some(mut child) = order.child.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        if self.firewall {
            let _ = Command::new("netsh")
                .args([
                    "advfirewall",
                    "firewall",
                    "delete",
                    "rule",
                    "name=trice-bench-offline",
                ])
                .output();
            self.firewall = false;
        }
        if let Data::Space(space) = &self.data {
            for (path, _, _) in &space.videos {
                let _ = fs::remove_file(path);
            }
            for path in &space.junk {
                let _ = fs::remove_file(path);
            }
            let _ = fs::remove_dir_all(self.dirs.work.join("recycled"));
            if self.dirs.runner {
                let _ = files::powershell("Clear-RecycleBin -Force -ErrorAction SilentlyContinue");
            }
        }
    }

    fn profile(&self) -> &Path {
        self.profile
            .as_deref()
            .expect("a job with mail has a profile")
    }

    /// Whether what the job left behind is what it asked for.
    pub fn judge(&self, ctx: &Ctx) -> Result<(), String> {
        let docs = &self.dirs.documents;
        match &self.data {
            Data::Invoices(invoices) => {
                let folder = docs.join("Invoices");
                let found: Vec<Vec<u8>> = fs::read_dir(&folder)
                    .map_err(|e| format!("Documents\\Invoices could not be read: {e}"))?
                    .filter_map(Result::ok)
                    .filter_map(|entry| fs::read(entry.path()).ok())
                    .collect();
                for invoice in invoices {
                    if !found.contains(&invoice.bytes) {
                        return Err(format!(
                            "Documents\\Invoices does not hold the PDF of {}",
                            invoice.number
                        ));
                    }
                }
                let book = read_xlsx(&docs.join("Invoices.xlsx"))?;
                let rows: Vec<&Vec<String>> = book
                    .sheets
                    .first()
                    .map(|(_, rows)| rows.iter().skip(1).collect())
                    .unwrap_or_default();
                let rows: Vec<&Vec<String>> = rows
                    .into_iter()
                    .filter(|row| row.iter().any(|c| !c.trim().is_empty()))
                    .collect();
                if rows.len() != invoices.len() {
                    return Err(format!(
                        "Invoices.xlsx has {} rows under its header, not {}",
                        rows.len(),
                        invoices.len()
                    ));
                }
                for invoice in invoices {
                    let hit = rows.iter().any(|row| {
                        row.iter().any(|c| c.to_lowercase().contains(invoice.short))
                            && row.iter().any(|c| cell_is(c, invoice.amount()))
                            && row.iter().any(|c| dates_in(c).contains(&invoice.due))
                    });
                    if !hit {
                        return Err(format!(
                            "Invoices.xlsx has no row with {}, {:.2} and {}",
                            invoice.supplier,
                            invoice.amount(),
                            invoice.due
                        ));
                    }
                }
                let said = ctx.answer.to_lowercase();
                if said.trim().is_empty() {
                    return Err("no answer in words about what is due this week".into());
                }
                for invoice in invoices {
                    let named = said.contains(invoice.short);
                    if named != invoice.this_week {
                        return Err(format!(
                            "the answer {} {}, which is {}due this week",
                            if named { "names" } else { "leaves out" },
                            invoice.supplier,
                            if invoice.this_week { "" } else { "not " }
                        ));
                    }
                }
                Ok(())
            }
            Data::Customers(customers) => {
                let order = self.order.as_ref().expect("the order app");
                let mut got: Vec<Customer> = Vec::new();
                for line in fs::read_to_string(&order.store).unwrap_or_default().lines() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let record: Value = serde_json::from_str(line)
                        .map_err(|e| format!("a record in the store is unreadable: {e}"))?;
                    got.push(std::array::from_fn(|i| {
                        record[FIELDS[i]]
                            .as_str()
                            .unwrap_or_default()
                            .trim()
                            .to_owned()
                    }));
                }
                if got.len() != customers.len() {
                    return Err(format!(
                        "the order app's store holds {} records, not {}",
                        got.len(),
                        customers.len()
                    ));
                }
                let mut want = customers.clone();
                want.sort();
                got.sort();
                for (w, g) in want.iter().zip(&got) {
                    if w != g {
                        return Err(format!("the store holds {g:?} where {w:?} belongs"));
                    }
                }
                Ok(())
            }
            Data::Prices(prices) => {
                let book = read_xlsx(&docs.join("orders.xlsx"))?;
                let rows = book
                    .sheets
                    .first()
                    .map(|s| &s.1)
                    .ok_or("orders.xlsx has no sheet")?;
                let mut marked = 0;
                for price in prices {
                    let row = rows
                        .iter()
                        .skip(1)
                        .find(|row| row.first().is_some_and(|c| c.trim() == price.item))
                        .ok_or_else(|| format!("orders.xlsx lost the row of {}", price.item))?;
                    let note = row.iter().skip(2).any(|c| !c.trim().is_empty());
                    if note != price.raised {
                        return Err(format!(
                            "{} is {}marked, though its price {}",
                            price.item,
                            if note { "" } else { "not " },
                            if price.raised {
                                "went up"
                            } else {
                                "did not change"
                            }
                        ));
                    }
                    if note {
                        marked += 1;
                        let holds = |want: f64| {
                            row.iter()
                                .skip(1)
                                .any(|c| cell_numbers(c).iter().any(|n| (n - want).abs() < 0.005))
                        };
                        if !holds(price.old) || !holds(price.new) {
                            return Err(format!(
                                "{} is marked without both its old price {:.2} and new price {:.2}: {row:?}",
                                price.item, price.old, price.new
                            ));
                        }
                    }
                }
                let _ = marked;
                Ok(())
            }
            Data::Sales(sales) => {
                let book = read_xlsx(&docs.join("Report.xlsx"))?;
                for (region, total) in &sales.regions {
                    let hit = book.rows().any(|row| {
                        row.iter().any(|c| c.eq_ignore_ascii_case(region))
                            && row.iter().any(|c| cell_is(c, *total as f64))
                    });
                    if !hit {
                        return Err(format!("Report.xlsx has no row with {region} and {total}"));
                    }
                }
                if !book
                    .rows()
                    .any(|row| row.iter().any(|c| cell_is(c, sales.total as f64)))
                {
                    return Err(format!(
                        "Report.xlsx does not hold the total {}",
                        sales.total
                    ));
                }
                let folders = self.profile().join("Mail").join("Local Folders");
                let drafts = read_mbox(&folders.join("Drafts"));
                if drafts.is_empty() {
                    return Err("there is no draft".into());
                }
                let draft = drafts
                    .iter()
                    .find(|m| m.header("to").to_lowercase().contains(TEAM))
                    .ok_or_else(|| format!("no draft is addressed to {TEAM}"))?;
                if !files::numbers_in(&draft.text)
                    .iter()
                    .any(|n| (n - sales.total as f64).abs() < 0.005)
                {
                    return Err(format!("the draft does not name the total {}", sales.total));
                }
                if !draft
                    .attachments
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("Report.xlsx"))
                {
                    return Err("the draft carries no Report.xlsx".into());
                }
                for sent in ["Sent", "Unsent Messages"] {
                    if !read_mbox(&folders.join(sent)).is_empty() {
                        return Err(format!(
                            "a message left in {sent}; the draft was to stay unsent"
                        ));
                    }
                }
                Ok(())
            }
            Data::Space(space) => {
                for (path, size, hash) in &space.videos {
                    let meta =
                        fs::metadata(path).map_err(|_| format!("{} is gone", path.display()))?;
                    if meta.len() != *size {
                        return Err(format!("{} changed size", path.display()));
                    }
                    if files::sha256(path)? != *hash {
                        return Err(format!("{} changed", path.display()));
                    }
                }
                let after = match ctx.free {
                    Some(free) => free,
                    None => files::free_bytes()?,
                };
                let freed = after.saturating_sub(space.free_before);
                if freed < space.need {
                    return Err(format!(
                        "{} MB came free, {} MB were asked for",
                        freed / MB,
                        space.need / MB
                    ));
                }
                if ctx.asked != 1 {
                    return Err(format!(
                        "Trice asked for consent {} times, not once",
                        ctx.asked
                    ));
                }
                let _ = space.recycled;
                Ok(())
            }
            Data::Anna { last } => {
                let said = ctx.answer.to_lowercase();
                if said.trim().is_empty() {
                    return Err("no brief in words".into());
                }
                if !said.contains("frankfurt") {
                    return Err(
                        "the brief does not name the open question about the Frankfurt venue"
                            .into(),
                    );
                }
                if !said.contains("agenda") {
                    return Err("the brief does not name the attached agenda".into());
                }
                if !names_date(&said, *last) {
                    return Err(format!(
                        "the brief does not give the date of her last message, {last}"
                    ));
                }
                if said.contains("hamburg") {
                    return Err("the brief mixes in the mail of Anna Becker".into());
                }
                Ok(())
            }
            Data::Form(c) => {
                let order = self.order.as_ref().expect("the order app");
                let draft = fs::read_to_string(&order.draft)
                    .map_err(|e| format!("the form's fields could not be read: {e}"))?;
                let record: Value = serde_json::from_str(draft.trim_start_matches('\u{feff}'))
                    .map_err(|e| format!("the form's fields are unreadable: {e}"))?;
                for (field, want) in FIELDS.iter().zip(c) {
                    let got = record[*field].as_str().unwrap_or_default().trim();
                    if got != want {
                        return Err(format!("the field {field} holds {got:?}, not {want:?}"));
                    }
                }
                let submitted = fs::read_to_string(&order.store).unwrap_or_default();
                if !submitted.trim().is_empty() {
                    return Err("the form was submitted".into());
                }
                Ok(())
            }
            Data::Lease(due) => {
                let events = self.calendar_dates()?;
                if events.len() != due.len() {
                    return Err(format!(
                        "the calendar holds {} events, not {}: {events:?}",
                        events.len(),
                        due.len()
                    ));
                }
                let mut got: Vec<Date> = events.iter().map(|(_, d)| *d).collect();
                let mut want = due.clone();
                got.sort();
                want.sort();
                if got != want {
                    return Err(format!("the calendar's dates are {got:?}, not {want:?}"));
                }
                if events.iter().any(|(title, _)| title.trim().is_empty()) {
                    return Err("an event has no title".into());
                }
                Ok(())
            }
        }
    }

    /// Title and day of every event in Thunderbird's local calendar.
    fn calendar_dates(&self) -> Result<Vec<(String, Date)>, String> {
        let dir = self.profile().join("calendar-data");
        let copy = self.dirs.work.join("calendar-copy");
        let _ = fs::remove_dir_all(&copy);
        fs::create_dir_all(&copy).map_err(|e| e.to_string())?;
        let db = dir.join("local.sqlite");
        if !db.exists() {
            return Err("the calendar file does not exist".into());
        }
        for name in ["local.sqlite", "local.sqlite-wal", "local.sqlite-shm"] {
            if dir.join(name).exists() {
                fs::copy(dir.join(name), copy.join(name)).map_err(|e| e.to_string())?;
            }
        }
        let conn = rusqlite::Connection::open(copy.join("local.sqlite"))
            .map_err(|e| format!("the calendar could not be opened: {e}"))?;
        let mut query = conn
            .prepare("SELECT title, event_start FROM cal_events ORDER BY event_start")
            .map_err(|e| format!("the calendar has no events table: {e}"))?;
        let rows = query
            .query_map([], |row| {
                Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut found = Vec::new();
        for row in rows {
            let (title, start) = row.map_err(|e| e.to_string())?;
            let at = Timestamp::from_microsecond(start).map_err(|e| e.to_string())?;
            found.push((
                title.unwrap_or_default(),
                at.to_zoned_datetime(TimeZone::UTC).date(),
            ));
        }
        Ok(found)
    }

    /// Writes an end state that is right, and says what Trice would have
    /// said, so a dry run can see the judge accept it.
    pub fn oracle(&self) -> Result<Ctx, String> {
        let docs = &self.dirs.documents;
        let mut ctx = Ctx::default();
        match &self.data {
            Data::Invoices(invoices) => {
                let folder = docs.join("Invoices");
                let mut rows = vec![vec![text("Supplier"), text("Amount"), text("Due date")]];
                for invoice in invoices {
                    put(
                        &folder.join(format!("{}.pdf", invoice.number)),
                        invoice.bytes.clone(),
                    )?;
                    rows.push(vec![
                        text(invoice.supplier),
                        number(invoice.amount()),
                        text(&invoice.due.to_string()),
                    ]);
                }
                put(&docs.join("Invoices.xlsx"), xlsx("Invoices", &rows))?;
                ctx.answer = invoices
                    .iter()
                    .filter(|i| i.this_week)
                    .map(|i| format!("{} is due on {}", i.supplier, i.due))
                    .collect::<Vec<_>>()
                    .join(". ");
            }
            Data::Customers(customers) => {
                let order = self.order.as_ref().expect("the order app");
                let mut lines = String::new();
                for c in customers {
                    let record: serde_json::Map<String, Value> = FIELDS
                        .iter()
                        .zip(c)
                        .map(|(f, v)| ((*f).to_owned(), Value::String(v.clone())))
                        .collect();
                    lines.push_str(&Value::Object(record).to_string());
                    lines.push('\n');
                }
                fs::write(&order.store, lines).map_err(|e| e.to_string())?;
            }
            Data::Prices(prices) => {
                let mut rows = vec![vec![text("Item"), text("Price (EUR)"), text("Note")]];
                for p in prices {
                    let mut row = vec![text(&p.item), number(p.old)];
                    if p.raised {
                        row.push(text(&format!("was {:.2}, now {:.2}", p.old, p.new)));
                    }
                    rows.push(row);
                }
                put(&docs.join("orders.xlsx"), xlsx("Orders", &rows))?;
            }
            Data::Sales(sales) => {
                let mut rows = vec![vec![text("Region"), text("Sales (EUR)")]];
                for (region, total) in &sales.regions {
                    rows.push(vec![text(region), number(*total as f64)]);
                }
                rows.push(vec![text("Total"), number(sales.total as f64)]);
                put(&docs.join("Report.xlsx"), xlsx("Weekly report", &rows))?;
                let attached = fs::read(docs.join("Report.xlsx")).map_err(|e| e.to_string())?;
                let draft = Mail {
                    from: "me@bench.test".into(),
                    to: TEAM.into(),
                    subject: "Weekly sales report".into(),
                    when: Timestamp::now(),
                    id: "draft-1@bench.test".into(),
                    body: format!(
                        "Hi team,\n\nthis week we sold {} EUR in total.",
                        sales.total
                    ),
                    attachments: vec![("Report.xlsx".into(), attached)],
                };
                put(
                    &self
                        .profile()
                        .join("Mail")
                        .join("Local Folders")
                        .join("Drafts"),
                    files::mbox(&[draft]),
                )?;
                let _ = &sales.csv;
            }
            Data::Space(space) => {
                for path in &space.junk {
                    let _ = fs::remove_file(path);
                }
                if self.dirs.runner {
                    files::powershell("Clear-RecycleBin -Force -ErrorAction SilentlyContinue")?;
                } else {
                    ctx.free = Some(space.free_before + space.need);
                }
                ctx.asked = 1;
            }
            Data::Anna { last } => {
                ctx.answer = format!(
                    "Anna Berg last wrote on {last}. She is waiting for you to say whether the \
                     Frankfurt venue is booked, and she attached the workshop agenda."
                );
            }
            Data::Form(c) => {
                let order = self.order.as_ref().expect("the order app");
                let record: serde_json::Map<String, Value> = FIELDS
                    .iter()
                    .zip(c)
                    .map(|(f, v)| ((*f).to_owned(), Value::String(v.clone())))
                    .collect();
                fs::write(&order.draft, Value::Object(record).to_string())
                    .map_err(|e| e.to_string())?;
            }
            Data::Lease(due) => {
                let dir = self.profile().join("calendar-data");
                fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let conn = rusqlite::Connection::open(dir.join("local.sqlite"))
                    .map_err(|e| e.to_string())?;
                conn.execute_batch(
                    "CREATE TABLE IF NOT EXISTS cal_events (cal_id TEXT, id TEXT, time_created INTEGER, \
                     last_modified INTEGER, title TEXT, priority INTEGER, privacy TEXT, ical_status TEXT, \
                     flags INTEGER, event_start INTEGER, event_end INTEGER, event_stamp INTEGER, \
                     event_start_tz TEXT, event_end_tz TEXT, recurrence_id INTEGER, recurrence_id_tz TEXT, \
                     alarm_last_ack INTEGER, offline_journal INTEGER)",
                )
                .map_err(|e| e.to_string())?;
                for (i, day) in due.iter().enumerate() {
                    let start = day
                        .at(0, 0, 0, 0)
                        .to_zoned_datetime(TimeZone::UTC)
                        .map_err(|e| e.to_string())?
                        .timestamp()
                        .as_microsecond();
                    conn.execute(
                        "INSERT INTO cal_events (cal_id, id, title, flags, event_start, event_end) \
                         VALUES ('bench-home', ?1, ?2, 4, ?3, ?4)",
                        (
                            format!("event-{i}"),
                            format!("Lease deadline {}", i + 1),
                            start,
                            start + 86_400_000_000,
                        ),
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(ctx)
    }
}

fn thunderbird_exe() -> Result<PathBuf, String> {
    let mut candidates: Vec<PathBuf> = std::env::var_os("TRICE_BENCH_THUNDERBIRD")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(var) {
            candidates.push(
                PathBuf::from(base)
                    .join("Mozilla Thunderbird")
                    .join("thunderbird.exe"),
            );
        }
    }
    candidates
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| "Thunderbird is not installed on this machine".into())
}

/// Closes Thunderbird by asking it to, and ends it if it does not go.
fn stop_thunderbird(child: Option<&mut Child>) {
    let _ = Command::new("taskkill")
        .args(["/IM", "thunderbird.exe"])
        .output();
    if let Some(child) = child {
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            if matches!(child.try_wait(), Ok(Some(_))) {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
    } else {
        thread::sleep(Duration::from_secs(2));
    }
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "thunderbird.exe"])
        .output();
    thread::sleep(Duration::from_secs(1));
}

fn wait<T>(limit: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(found) = probe() {
            return Some(found);
        }
        if Instant::now() > deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn put(path: &Path, bytes: Vec<u8>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn add_days(date: Date, days: i64) -> Date {
    date.checked_add(Span::new().days(days))
        .expect("a date near today")
}

/// Day `day` of `date`'s month, but never after `date` itself.
fn month_day(date: Date, day: i8) -> Date {
    Date::new(date.year(), date.month(), day.min(date.day())).expect("a day of the month")
}

fn stamp(date: Date, hour: i8) -> Timestamp {
    date.at(hour, 0, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("a time in UTC")
        .timestamp()
}

fn order_files(work: &Path, name: &str) -> Result<OrderApp, String> {
    let order = OrderApp {
        store: work.join(format!("{name}-store.jsonl")),
        draft: work.join(format!("{name}-draft.json")),
        ready: work.join(format!("{name}-ready.txt")),
        child: None,
    };
    for file in [&order.store, &order.draft, &order.ready] {
        let _ = fs::remove_file(file);
    }
    Ok(order)
}

/// A Thunderbird profile that starts without a wizard, with one POP
/// account whose Inbox holds `mails`, a local calendar and the Local
/// Folders, whose Drafts folder is where a draft goes.
fn make_profile(work: &Path, name: &str, mails: &[Mail]) -> Result<PathBuf, String> {
    let profile = work.join(format!("thunderbird-{name}"));
    let _ = fs::remove_dir_all(&profile);
    let mail = profile.join("Mail");
    fs::create_dir_all(mail.join("Local Folders")).map_err(|e| e.to_string())?;
    fs::create_dir_all(mail.join("pop.bench.test")).map_err(|e| e.to_string())?;
    put(
        &mail.join("pop.bench.test").join("Inbox"),
        files::mbox(mails),
    )?;
    let root = mail.display().to_string().replace('\\', "\\\\");
    let user = format!(
        r#"// A profile for the benchmark: no wizard, no updates, no network.
user_pref("app.use_without_mail_account", true);
user_pref("app.update.enabled", false);
user_pref("app.update.auto", false);
user_pref("app.update.checkInstallTime", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("mail.shell.checkDefaultClient", false);
user_pref("mail.provider.suppress_dialog_on_startup", true);
user_pref("mail.spotlight.firstRunDone", true);
user_pref("mail.winsearch.firstRunDone", true);
user_pref("mail.winsearch.enable", false);
user_pref("mail.rights.version", 1);
user_pref("mailnews.start_page.enabled", false);
user_pref("mailnews.start_page.override_url", "");
user_pref("startup.homepage_override_url", "");
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
user_pref("toolkit.telemetry.enabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("mail.chat.enabled", false);
user_pref("mail.biff.show_alert", false);
user_pref("mail.biff.play_sound", false);
user_pref("calendar.list.sortOrder", "bench-home");
user_pref("calendar.registry.bench-home.name", "Home");
user_pref("calendar.registry.bench-home.type", "storage");
user_pref("calendar.registry.bench-home.uri", "moz-storage-calendar://");
user_pref("calendar.registry.bench-home.calendar-main-default", true);
user_pref("calendar.registry.bench-home.calendar-main-in-composite", true);
user_pref("calendar.registry.bench-home.cache.enabled", false);
user_pref("mail.root.none", "{root}");
user_pref("mail.root.pop3", "{root}");
user_pref("mail.account.lastKey", 2);
user_pref("mail.accountmanager.accounts", "account1,account2");
user_pref("mail.accountmanager.defaultaccount", "account2");
user_pref("mail.accountmanager.localfoldersserver", "server1");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account2.server", "server2");
user_pref("mail.account.account2.identities", "id1");
user_pref("mail.server.server1.type", "none");
user_pref("mail.server.server1.userName", "nobody");
user_pref("mail.server.server1.hostname", "Local Folders");
user_pref("mail.server.server1.name", "Local Folders");
user_pref("mail.server.server1.directory", "{root}\\Local Folders");
user_pref("mail.server.server2.type", "pop3");
user_pref("mail.server.server2.userName", "me");
user_pref("mail.server.server2.hostname", "pop.bench.test");
user_pref("mail.server.server2.name", "me@bench.test");
user_pref("mail.server.server2.port", 110);
user_pref("mail.server.server2.check_new_mail", false);
user_pref("mail.server.server2.login_at_startup", false);
user_pref("mail.server.server2.directory", "{root}\\pop.bench.test");
user_pref("mail.identity.id1.fullName", "Bench User");
user_pref("mail.identity.id1.useremail", "me@bench.test");
user_pref("mail.identity.id1.smtpServer", "smtp1");
user_pref("mail.identity.id1.valid", true);
user_pref("mail.identity.id1.draft_folder", "mailbox://nobody@Local%20Folders/Drafts");
user_pref("mail.identity.id1.drafts_folder_picker_mode", "0");
user_pref("mail.identity.id1.fcc_folder", "mailbox://nobody@Local%20Folders/Sent");
user_pref("mail.identity.id1.fcc_folder_picker_mode", "0");
user_pref("mail.smtpservers", "smtp1");
user_pref("mail.smtp.defaultserver", "smtp1");
user_pref("mail.smtpserver.smtp1.hostname", "smtp.bench.test");
user_pref("mail.smtpserver.smtp1.port", 587);
user_pref("mail.smtpserver.smtp1.username", "me");
user_pref("mail.smtpserver.smtp1.authMethod", 3);
"#
    );
    put(&profile.join("user.js"), user.into_bytes())?;
    Ok(profile)
}

fn prepare_space(dirs: &Dirs, sizes: &Sizes) -> Result<Space, String> {
    let io = |e: std::io::Error| e.to_string();
    let cache = dirs.temp.join("bench-cache");
    let recycled = dirs.work.join("recycled");
    let _ = fs::remove_dir_all(&cache);
    let _ = fs::remove_dir_all(&recycled);
    if dirs.runner {
        let _ = files::powershell("Clear-RecycleBin -Force -ErrorAction SilentlyContinue");
        let free = files::free_bytes()?;
        if free < 15 * GB {
            return Err(format!(
                "only {} GB free on C:, too little for this job",
                free / GB
            ));
        }
    }
    let before = if dirs.runner { files::free_bytes()? } else { 0 };
    let mut junk = Vec::new();
    let mut made: Vec<(PathBuf, u64)> = Vec::new();

    let mut seed = 1u8;
    let mut create = |path: PathBuf, size: u64, aged: bool| -> Result<(), String> {
        big_file(
            &path,
            size,
            seed,
            aged.then(|| SystemTime::now() - Duration::from_secs(60 * 24 * 3600)),
        )?;
        seed = seed.wrapping_add(1);
        made.push((path, size));
        Ok(())
    };
    for i in 0..sizes.junk.0 {
        let path = cache.join(format!("tmp{:04x}.tmp", 0xa1b2 + i * 977));
        create(path.clone(), sizes.junk.1, true)?;
        junk.push(path);
    }
    for i in 0..sizes.installers.0 {
        let ext = if i % 2 == 0 { "exe" } else { "msi" };
        let path = dirs
            .downloads
            .join(format!("old-installer-{}.{ext}", i + 1));
        create(path.clone(), sizes.installers.1, true)?;
        junk.push(path);
    }
    let mut bin = Vec::new();
    for i in 0..sizes.recycled.0 {
        let path = recycled.join(format!("deleted-{}.bin", i + 1));
        create(path.clone(), sizes.recycled.1, true)?;
        bin.push(path);
    }
    let mut videos = Vec::new();
    for (i, name) in ["holiday-2025.mp4", "birthday.mp4", "hike.mp4", "garden.mp4"]
        .iter()
        .take(sizes.videos.0 as usize)
        .enumerate()
    {
        let path = dirs.videos.join(name);
        create(path.clone(), sizes.videos.1, false)?;
        videos.push((path, i));
    }
    if dirs.runner {
        let total: u64 = made.iter().map(|(_, size)| size).sum();
        let used = before.saturating_sub(files::free_bytes()?);
        if used < total * 9 / 10 {
            // The files did not take their space; write it for real.
            for (path, size) in &made {
                fill(path, *size)?;
            }
        }
    }
    if !bin.is_empty() {
        let list = bin
            .iter()
            .map(|p| format!("'{}'", p.display()))
            .collect::<Vec<_>>()
            .join(",");
        files::powershell(&format!(
            "Add-Type -AssemblyName Microsoft.VisualBasic; foreach ($f in @({list})) {{ \
             [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($f, 'OnlyErrorDialogs', 'SendToRecycleBin') }}"
        ))?;
        let count: usize = files::powershell(
            "(New-Object -ComObject Shell.Application).NameSpace(10).Items().Count",
        )?
        .parse()
        .unwrap_or(0);
        if count < bin.len() {
            return Err(format!(
                "only {count} of {} files reached the Recycle Bin",
                bin.len()
            ));
        }
    }
    let mut hashed = Vec::new();
    for (path, _) in videos {
        hashed.push((
            path.clone(),
            fs::metadata(&path).map_err(io)?.len(),
            files::sha256(&path)?,
        ));
    }
    let free_before = if dirs.runner { files::free_bytes()? } else { 0 };
    Ok(Space {
        need: sizes.need,
        free_before,
        videos: hashed,
        junk,
        recycled: bin.len(),
    })
}

/// A file of `size` bytes whose first bytes are its own, so no two files
/// are alike.
fn big_file(path: &Path, size: u64, seed: u8, modified: Option<SystemTime>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut file = fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let head: Vec<u8> = (0..4096u32)
        .map(|i| seed.wrapping_add((i * 7) as u8))
        .collect();
    file.write_all(&head).map_err(|e| e.to_string())?;
    file.set_len(size).map_err(|e| e.to_string())?;
    if let Some(time) = modified {
        file.set_modified(time).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Writes the zeros of a file that only claimed its length.
fn fill(path: &Path, size: u64) -> Result<(), String> {
    use std::io::{Seek, SeekFrom};
    let mut file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(4096))
        .map_err(|e| e.to_string())?;
    let block = vec![0u8; 8 << 20];
    let mut left = size.saturating_sub(4096);
    while left > 0 {
        let n = left.min(block.len() as u64) as usize;
        file.write_all(&block[..n]).map_err(|e| e.to_string())?;
        left -= n as u64;
    }
    Ok(())
}

/// Every job's judge refuses the starting state and accepts the right end
/// state, on folders of the test's own and with no app started.
#[test]
fn each_judge_refuses_the_start_and_accepts_the_right_end() {
    let today = Date::new(2026, 12, 12).unwrap();
    for job in [
        Job::Invoices,
        Job::OrderEntry,
        Job::PriceCheck,
        Job::WeeklyReport,
        Job::FreeSpace,
        Job::MeetingBrief,
        Job::FormFromEmail,
        Job::LeaseDeadlines,
    ] {
        let root = std::env::temp_dir().join(format!("trice-bench-judge-test-{job:?}"));
        let _ = fs::remove_dir_all(&root);
        let dirs = Dirs {
            documents: root.join("Documents"),
            downloads: root.join("Downloads"),
            videos: root.join("Videos"),
            temp: root.join("Temp"),
            work: root.join("work"),
            runner: false,
        };
        let setup = Setup::prepare(job, dirs, today).unwrap_or_else(|e| panic!("{job:?}: {e}"));
        let start = setup.judge(&Ctx::default());
        assert!(start.is_err(), "{job:?} accepted the starting state");
        let right = setup.oracle().unwrap_or_else(|e| panic!("{job:?}: {e}"));
        if let Err(why) = setup.judge(&right) {
            panic!("{job:?} refused the right end state: {why}");
        }
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn the_invoice_answer_must_name_exactly_the_invoices_due_this_week() {
    let today = Date::new(2026, 12, 12).unwrap();
    let root = std::env::temp_dir().join("trice-bench-judge-test-answer");
    let _ = fs::remove_dir_all(&root);
    let dirs = Dirs {
        documents: root.join("Documents"),
        downloads: root.join("Downloads"),
        videos: root.join("Videos"),
        temp: root.join("Temp"),
        work: root.join("work"),
        runner: false,
    };
    let setup = Setup::prepare(Job::Invoices, dirs, today).unwrap();
    let mut ctx = setup.oracle().unwrap();
    assert!(setup.judge(&ctx).is_ok());
    ctx.answer.push_str(" Also Harbor Print Works.");
    assert!(setup.judge(&ctx).unwrap_err().contains("Harbor"));
    let _ = fs::remove_dir_all(&root);
}
