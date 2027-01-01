//! `plc ledger` — plain-text ledger tracking, kept as your daily notes are.
//!
//! Transactions live in a ledger file per day, in a tree of their own (see
//! [`place`]), marked by a `+ledger` filename postfix and tagged `@ledger`:
//!
//! ```text
//! notes/management/ledger/2026/07/2026-07-19+ledger.md
//! ```
//!
//! `plc ledger add` formats a transaction line and appends it to today's ledger in
//! one shot (seeding the header first if the file is new). A transaction line is:
//!
//! ```text
//! $ <±amount> [CUR]  @account  (#category | > @account2)  [memo…]
//! ```
//!
//! `-` is an expense (outflow), `+` income (inflow), and `> @dest` a transfer;
//! accounts/categories are links, so the link/orphans engine still sees
//! them. See `plc_ledger` for the full grammar. Bare `plc ledger` just seeds
//! and prints today's ledger path so you can open it by hand.

use std::fmt::Write as _;
use std::path::Path;

use chrono::{DateTime, Datelike, FixedOffset, Local, LocalResult, NaiveDate, TimeZone};
use clap::{Args, Parser, Subcommand, ValueEnum};
use plc_cli::calview::{self, Cells, ColorArgs, Format, Heat, Layout};
use plc_core::calendar::{self, MonthStats, YearStats};
use plc_core::note::{self, NoteOpts};
use plc_core::notes::TIMESTAMP_FMT;
use plc_core::rc;
use plc_core::settings::{normalize_name, Settings};
use plc_core::vault::Palace;
use plc_core::when::{self, Scope};
use plc_ledger::{self as ledger, Filter, Kind, Measure, State, Transaction};

use crate::config;
use crate::place::{self, LEDGER};

/// The vault's default currency: `$PLC_CURRENCY` if set, else the config's
/// `currency`, else `EUR`. (`ledger add --cur` overrides this per transaction.)
fn resolved_currency(palace: &Palace) -> String {
    currency_from(&Settings::load(palace.root()))
}

/// Currency from an already-loaded `Settings`: `$PLC_CURRENCY` > config > `EUR`.
fn currency_from(settings: &Settings) -> String {
    match std::env::var("PLC_CURRENCY") {
        Ok(c) if !c.trim().is_empty() => c.trim().to_uppercase(),
        _ => settings
            .currency
            .clone()
            .unwrap_or_else(|| "EUR".to_string()),
    }
}

/// Which declared set `account` operates on. Physical accounts and ephemeral
/// categories are the same essence (named ledger buckets), so one command with
/// a `--physical` / `--ephemeral` flag serves both.
#[derive(Clone, Copy)]
enum Decl {
    Account,
    Category,
}

impl Decl {
    fn label(self) -> &'static str {
        match self {
            Decl::Account => "account",
            Decl::Category => "category",
        }
    }
    fn plural(self) -> &'static str {
        match self {
            Decl::Account => "accounts",
            Decl::Category => "categories",
        }
    }
    fn sigil(self) -> char {
        match self {
            Decl::Account => '@',
            Decl::Category => '#',
        }
    }
    /// The `plc ledger account` flag that selects this kind.
    fn flag(self) -> &'static str {
        match self {
            Decl::Account => "--physical",
            Decl::Category => "--ephemeral",
        }
    }
}

/// The money scale for heatmaps (fixed buckets, currency units).
fn money_heat(cells: Cells) -> Heat {
    let labels = ["empty", "<5", "<20", "<50", "≥50"];
    Heat {
        bounds: calendar::MONEY_BOUNDS,
        labels: labels.map(String::from),
        cells,
    }
}

#[derive(Parser)]
#[command(name = "plc-ledger", bin_name = "plc ledger", version)]
pub struct Cli {
    #[command(subcommand)]
    cmd: Option<LedgerCmd>,
}

#[derive(Subcommand)]
enum LedgerCmd {
    /// Append a transaction to today's ledger.
    Add(AddArgs),
    /// Edit a transaction by its ^id (a unique prefix, git-style). Bare = print
    /// its file path:line for an editor; with flags = apply the changes in place.
    Edit(EditArgs),
    /// Summarize transactions across all ledgers (net, by category, by account).
    Report(ReportArgs),
    /// List matching transactions chronologically with a running total.
    Reg(ReportArgs),
    /// Short balance snapshot: net worth, account balances, recent transactions.
    #[command(alias = "bal")]
    Balance(BalanceArgs),
    /// Verify balance assertions (and, with --strict, undeclared names).
    Check(CheckArgs),
    /// Calendar heatmap / plot of daily spend, à la `plc stat`.
    Stat(LedgerStatArgs),
    /// Reformat every ledger file in place (canonical spacing / wrapping).
    Fmt(FmtArgs),
    /// Manage/list the known accounts (`--physical`) and categories
    /// (`--ephemeral`). Bare = list both; `-a` add NAME(s); `-d` delete;
    /// `-r` rename; `--import`.
    #[command(alias = "acc")]
    Account(AccountArgs),
    /// Show the latest transactions by date (recent-activity log).
    Last(LastArgs),
    /// Remove the transaction most recently written by `add`.
    Undo,
    /// Remove a transaction by its ^id (a unique prefix; the general form of undo).
    Rm(RmArgs),
}

#[derive(Args)]
pub struct RmArgs {
    /// The transaction's `^id`, with or without the `^` — a unique prefix is
    /// enough (git-style).
    #[arg(value_name = "ID")]
    id: String,
}

#[derive(Args)]
pub struct AccountArgs {
    /// Names to add (with `-a`) or delete (with `-d`). Omit to list.
    #[arg(value_name = "NAME")]
    names: Vec<String>,
    /// Add the named accounts/categories.
    #[arg(short = 'a', long = "add", conflicts_with_all = ["delete", "rename"])]
    add: bool,
    /// Delete the named entries.
    #[arg(short = 'd', long = "delete", conflicts_with = "rename")]
    delete: bool,
    /// Rename OLD to NEW across every ledger and the config (keeps each ^id).
    #[arg(short = 'r', long = "rename", num_args = 2, value_names = ["OLD", "NEW"])]
    rename: Vec<String>,
    /// Operate on physical accounts (`@`).
    #[arg(long = "physical", conflicts_with = "ephemeral")]
    physical: bool,
    /// Operate on ephemeral categories (`#`).
    #[arg(long = "ephemeral")]
    ephemeral: bool,
    /// Seed the set from every name already used across the ledgers.
    #[arg(long = "import", conflicts_with_all = ["delete", "add", "rename"])]
    import: bool,
}

#[derive(Args)]
pub struct LastArgs {
    /// How many recent transactions to show (default 10).
    #[arg(short = 'n', long = "recent", value_name = "N", default_value = "10")]
    recent: usize,
}

#[derive(Args)]
pub struct FmtArgs {
    /// Report which files would change, without writing them; exit 1 if any.
    #[arg(long = "check")]
    check: bool,
}

#[derive(Args)]
pub struct LedgerStatArgs {
    /// `DD [MM [YY]]`, as `plc stat` takes it: a day lists its
    /// transactions, `- MM YY` is a month, `- - YY` a year, none today.
    #[arg(value_name = "DD MM YY")]
    date: Vec<String>,
    /// Limit to transactions whose account/category/tag/memo contains
    /// PATTERN; repeat for any of several.
    #[arg(short = 'g', long = "grep", value_name = "PATTERN")]
    patterns: Vec<String>,
    /// How to show it, as `plc stat -f` does.
    #[arg(short = 'f', long, value_enum, value_name = "FORMAT")]
    format: Option<Format>,
    /// What to measure per day: `expense` (default), `income`, or `net`.
    #[arg(long = "of", value_name = "MEASURE", default_value = "expense")]
    of: String,
    /// Only cleared (`*`) transactions.
    #[arg(long = "cleared", conflicts_with = "pending")]
    cleared: bool,
    /// Only pending (`!`) transactions.
    #[arg(long = "pending")]
    pending: bool,
    #[command(flatten)]
    color: ColorArgs,
}

#[derive(Args)]
pub struct CheckArgs {
    /// Also flag accounts/categories/commodities used but never declared
    /// (`account NAME` / `category NAME` / `commodity CODE` directive lines).
    #[arg(long = "strict")]
    strict: bool,
    /// Once everything passes, record each account's current balance as a
    /// balance assertion (a checkpoint) in today's ledger.
    #[arg(long = "mark")]
    mark: bool,
}

#[derive(Args)]
pub struct ReportArgs {
    /// Keep only transactions whose account/category/tag/memo contains
    /// PATTERN (case-insensitive); repeat for any of several, as `stat -g`.
    #[arg(short = 'g', long = "grep", value_name = "PATTERN")]
    patterns: Vec<String>,
    /// Only cleared (`*`) transactions.
    #[arg(long = "cleared", conflicts_with = "pending")]
    cleared: bool,
    /// Only pending (`!`) transactions.
    #[arg(long = "pending")]
    pending: bool,
    /// Only on/after this date (YYYY-MM-DD).
    #[arg(long = "since", value_name = "YYYY-MM-DD")]
    since: Option<String>,
    /// Only on/before this date (YYYY-MM-DD).
    #[arg(long = "until", value_name = "YYYY-MM-DD")]
    until: Option<String>,
    /// `DD [MM [YY]]`, as `plc stat` takes it, `-` for a whole field: only
    /// that day, month (`- MM YY`) or year (`- - YY`). None is all time.
    #[arg(value_name = "DD MM YY", conflicts_with_all = ["since", "until"])]
    date: Vec<String>,
    /// Report only: cap the account/category/tag trees at N levels.
    #[arg(long = "depth", value_name = "N")]
    depth: Option<usize>,
}

#[derive(Args)]
pub struct BalanceArgs {
    /// Same filtering as `report`/`reg` (-g, --cleared/--pending, dates).
    #[command(flatten)]
    filter: ReportArgs,
    /// How many recent transactions to list (default 5).
    #[arg(short = 'n', long = "recent", value_name = "N", default_value = "5")]
    recent: usize,
}

#[derive(Args)]
pub struct AddArgs {
    /// Amount in the major unit, positive (e.g. 4.50). The direction comes from
    /// `--income`/`--to`, not a sign here. With `--assert`, the balance; with
    /// `-T "A = N"`, omitted (N is the balance).
    #[arg(value_name = "AMOUNT")]
    amount: Option<String>,
    /// Free-text payee/memo (all trailing words).
    #[arg(value_name = "MEMO")]
    memo: Vec<String>,
    /// Account the money moves through. Required unless `-T` supplies it.
    #[arg(short = 'a', long = "account", value_name = "ACCOUNT")]
    account: Option<String>,
    /// Symbolic transaction shape, an alternative to `-a`/`-c`/`--to`/`-i`/
    /// `--assert`: `"revolut -> food/out"` (expense), `"revolut -> cash"`
    /// (transfer, when the target is an account), `"revolut <- salary"` (income),
    /// `"revolut = 2300"` (assertion). Prefix a name with `@`/`#` to force
    /// account/category; otherwise a name is an account if it's declared.
    #[arg(short = 'T', long = "txn", value_name = "SPEC",
          conflicts_with_all = ["account", "category", "to", "income", "assert", "split"])]
    txn: Option<String>,
    /// Category for an expense or income.
    #[arg(short = 'c', long = "category", value_name = "CATEGORY")]
    category: Option<String>,
    /// Split the amount across categories: `--split CAT=AMOUNT` (repeatable).
    /// The legs must sum to AMOUNT. Conflicts with --category/--to.
    #[arg(long = "split", value_name = "CAT=AMOUNT", conflicts_with_all = ["category", "to"])]
    split: Vec<String>,
    /// Transfer the amount to this account instead of categorizing it.
    #[arg(long = "to", value_name = "ACCOUNT", conflicts_with_all = ["category", "income"])]
    to: Option<String>,
    /// Record as income (inflow). Default is an expense (outflow).
    #[arg(short = 'i', long = "income")]
    income: bool,
    /// Currency ISO code (default: $PLC_CURRENCY, else EUR).
    #[arg(long = "cur", value_name = "CUR")]
    currency: Option<String>,
    /// Project/event tag, nested with `/` (e.g. `japan-trip/work`). Repeatable.
    #[arg(short = 'p', long = "project", value_name = "PROJECT")]
    project: Vec<String>,
    /// Date: YYYY-MM-DD (local midnight) or a full `YYYY-MM-DD HH:MM:SS ±ZZZZ`
    /// timestamp (default: now).
    #[arg(short = 'd', long = "date", value_name = "DATE")]
    date: Option<String>,
    /// Mark the transaction cleared (`*`).
    #[arg(long = "cleared", conflicts_with = "pending")]
    cleared: bool,
    /// Mark the transaction pending (`!`).
    #[arg(long = "pending")]
    pending: bool,
    /// Declare any new account/category used here on the fly, instead of being
    /// rejected by the typo guard (when a declared set exists).
    #[arg(short = 'n', long = "new")]
    new: bool,
    /// Record a balance assertion (checkpoint) instead of a transaction: the
    /// AMOUNT is the asserted balance of the account, with no category. Needs
    /// only `-a ACCOUNT`.
    #[arg(long = "assert", conflicts_with_all = ["category", "to", "income", "split", "txn"])]
    assert: bool,
}

/// `plc ledger edit <ID>`: change one transaction, found by its `^id` (a unique
/// prefix suffices). With no field flags it just prints the transaction's
/// `path:line` (for an editor to open); any field flag applies the change in
/// place, keeping the frozen id. A `--date` that lands on another day moves the
/// entry to that day's ledger file.
#[derive(Args)]
pub struct EditArgs {
    /// The transaction's `^id`, with or without the `^` — a unique prefix is
    /// enough (git-style).
    #[arg(value_name = "ID")]
    id: String,
    /// New amount in the major unit (arithmetic allowed); keeps the direction.
    #[arg(long = "amount", value_name = "AMOUNT")]
    amount: Option<String>,
    /// Replace the memo (empty string clears it).
    #[arg(long = "memo", value_name = "MEMO")]
    memo: Option<String>,
    /// Change the account the money moves through.
    #[arg(short = 'a', long = "account", value_name = "ACCOUNT")]
    account: Option<String>,
    /// Set the category (expense/income); clears any transfer/split.
    #[arg(
        short = 'c',
        long = "category",
        value_name = "CATEGORY",
        conflicts_with = "to"
    )]
    category: Option<String>,
    /// Make it a transfer to this account instead.
    #[arg(long = "to", value_name = "ACCOUNT")]
    to: Option<String>,
    /// Flip the direction to income (inflow).
    #[arg(short = 'i', long = "income", conflicts_with_all = ["expense", "to"])]
    income: bool,
    /// Flip the direction to expense (outflow).
    #[arg(long = "expense", conflicts_with = "to")]
    expense: bool,
    /// Change the currency ISO code.
    #[arg(long = "cur", value_name = "CUR")]
    currency: Option<String>,
    /// Replace the project tags (repeatable).
    #[arg(short = 'p', long = "project", value_name = "PROJECT")]
    project: Vec<String>,
    /// Drop all project tags.
    #[arg(long = "no-projects", conflicts_with = "project")]
    no_projects: bool,
    /// Change the date (YYYY-MM-DD or a full timestamp).
    #[arg(short = 'd', long = "date", value_name = "DATE")]
    date: Option<String>,
    /// Mark cleared (`*`).
    #[arg(long = "cleared", conflicts_with_all = ["pending", "uncleared"])]
    cleared: bool,
    /// Mark pending (`!`).
    #[arg(long = "pending", conflicts_with = "uncleared")]
    pending: bool,
    /// Clear the reconciliation state (uncleared).
    #[arg(long = "uncleared")]
    uncleared: bool,
    /// Set the balance assertion.
    #[arg(
        long = "assert",
        value_name = "BALANCE",
        allow_hyphen_values = true,
        conflicts_with = "no_assert"
    )]
    assert: Option<String>,
    /// Remove the balance assertion.
    #[arg(long = "no-assert")]
    no_assert: bool,
}

pub fn run(palace: &Palace, args: Cli) -> Result<String, String> {
    place::check(palace.root())?;
    match args.cmd {
        None => seed_today(palace),
        Some(LedgerCmd::Add(add_args)) => add(palace, add_args),
        Some(LedgerCmd::Edit(edit_args)) => edit(palace, edit_args),
        Some(LedgerCmd::Report(report_args)) => report(palace, report_args),
        Some(LedgerCmd::Reg(report_args)) => reg(palace, report_args),
        Some(LedgerCmd::Balance(balance_args)) => balance(palace, balance_args),
        Some(LedgerCmd::Check(check_args)) => {
            let settings = Settings::load(palace.root());
            let cur = currency_from(&settings);
            let root = palace.root().join(LEDGER);
            let out = ledger::check(
                &root,
                &cur,
                check_args.strict,
                &settings.accounts,
                &settings.categories,
            )?;
            if !check_args.mark {
                return Ok(out);
            }
            mark_balances(palace, &cur).map(|marked| format!("{out}\n{marked}"))
        }
        Some(LedgerCmd::Account(account_args)) => account_cmd(palace, account_args),
        Some(LedgerCmd::Last(last_args)) => last_log(palace, last_args),
        Some(LedgerCmd::Undo) => undo(palace),
        Some(LedgerCmd::Rm(rm_args)) => rm(palace, rm_args),
        Some(LedgerCmd::Stat(stat_args)) => stat(palace, stat_args),
        Some(LedgerCmd::Fmt(fmt_args)) => {
            let cur = resolved_currency(palace);
            let root = palace.root().join(LEDGER);
            let out = ledger::fmt(&root, &cur, fmt_args.check)?;
            // Like `rustfmt --check`: pending changes are a failure.
            if fmt_args.check && !out.contains("already formatted") {
                return Err(format!("ledger fmt:\n{out}"));
            }
            Ok(out)
        }
    }
}

/// `plc ledger stat`: `plc stat`'s calendar/plot/stats visuals over daily spend.
fn stat(palace: &Palace, args: LedgerStatArgs) -> Result<String, String> {
    let today = Local::now().date_naive();
    let scope = when::parse(&args.date, today)
        .map_err(|e| format!("ledger stat: {e}"))?;
    let measure = match args.of.as_str() {
        "expense" => Measure::Expense,
        "income" => Measure::Income,
        "net" => Measure::Net,
        o => {
            return Err(format!(
                "ledger stat: unknown --of: {o} (expected expense|income|net)"
            ))
        }
    };
    let unit = match measure {
        Measure::Expense => "spend",
        Measure::Income => "income",
        Measure::Net => "net",
    };
    let state = if args.cleared {
        Some(State::Cleared)
    } else if args.pending {
        Some(State::Pending)
    } else {
        None
    };
    let filter = Filter {
        state,
        patterns: args.patterns.iter().map(|p| p.to_lowercase()).collect(),
        ..Filter::default()
    };
    let cur = resolved_currency(palace);
    let root = palace.root().join(LEDGER);
    let money = |minor| calendar::fmt_money(minor, &cur);
    let heat = money_heat(args.color.cells());
    let format = args.format.unwrap_or(match scope {
        Scope::Day(_) => Format::List,
        _ => Format::Grid,
    });

    match (scope, format) {
        (Scope::Day(day), Format::List | Format::Tsv) => {
            let found = ledger::day_spend(&root, &cur, &filter, day, measure)?;
            Ok(if format == Format::Tsv {
                day_tsv(&found)
            } else {
                render_day(day, &found, unit, &cur)
            })
        }
        (Scope::Day(_), f) => Err(format!(
            "ledger stat: -f {} shows a month or a year: - MM YY",
            format_name(f)
        )),
        (_, Format::List) => {
            Err("ledger stat: -f list shows a day: DD MM YY".to_string())
        }
        (Scope::Month(y, m), f) => {
            let vals =
                ledger::daily_spend(&root, &cur, &filter, y, Some(m), measure)?;
            if f == Format::Tsv {
                return Ok(spend_tsv(&vals, scope.span().0));
            }
            let cutoff = (y == today.year() && m == today.month())
                .then_some(today.day());
            let st = calendar::month_stats(&vals, cutoff);
            let mut out = match f {
                Format::Plot => calview::plot_month(y, m, &vals, unit, &money),
                f => calview::month(y, m, &vals, layout(f), &heat, &money),
            };
            push_month_spend(&mut out, &st, y, m, unit, &cur);
            Ok(out)
        }
        (Scope::Year(y), f) => {
            let vals =
                ledger::daily_spend(&root, &cur, &filter, y, None, measure)?;
            if f == Format::Tsv {
                return Ok(spend_tsv(&vals, scope.span().0));
            }
            let cutoff = (y == today.year()).then_some(today.ordinal());
            let st = calendar::year_stats(&vals, y, cutoff);
            let mut out = match f {
                Format::Plot => calview::plot_year(y, &vals, unit, &money),
                f => calview::year(y, &vals, today, layout(f), &heat, &money),
            };
            push_year_spend(&mut out, &st, y, unit, &cur);
            Ok(out)
        }
    }
}

fn format_name(format: Format) -> String {
    format
        .to_possible_value()
        .map_or_else(String::new, |v| v.get_name().to_string())
}

fn layout(format: Format) -> Layout {
    match format {
        Format::Rows => Layout::Tab,
        _ => Layout::Git,
    }
}

/// An amount in minor units as `[-]<whole>.<cc>`.
fn decimal(minor: i64) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    let abs = minor.unsigned_abs();
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

/// `YYYY-MM-DD<TAB>amount` for each of `vals`, the days from `first`.
fn spend_tsv(vals: &[u64], first: NaiveDate) -> String {
    let lines: Vec<String> = first
        .iter_days()
        .zip(vals)
        .map(|(d, &v)| format!("{d}\t{}", decimal(v as i64)))
        .collect();
    lines.join("\n")
}

/// `line<TAB>amount` for each of a day's transactions.
fn day_tsv(found: &[(i64, Transaction)]) -> String {
    let lines: Vec<String> = found
        .iter()
        .map(|(v, t)| format!("{}\t{}", ledger::format_line(t), decimal(*v)))
        .collect();
    lines.join("\n")
}

/// A day's transactions, largest first, under their total.
fn render_day(
    day: NaiveDate,
    found: &[(i64, Transaction)],
    unit: &str,
    cur: &str,
) -> String {
    let date = day.format("%a %Y-%m-%d");
    let total: i64 = found.iter().map(|(v, _)| v).sum();
    let total = format!("{} {cur}", decimal(total));
    let mut out = match found.len() {
        0 => return format!("\n  {date}   no {unit}"),
        1 => format!("\n  {date}   {total} {unit} in 1 transaction\n\n"),
        n => format!("\n  {date}   {total} {unit} in {n} transactions\n\n"),
    };
    for (v, t) in found {
        let amount = decimal(*v);
        let _ = writeln!(out, "  {amount:>10}  {}", ledger::format_line(t));
    }
    out
}

/// The month spend Stats block (money-formatted; reworded from `plc stat`).
fn push_month_spend(out: &mut String, st: &MonthStats, y: i32, m: u32, unit: &str, cur: &str) {
    out.push_str("\n  ── Stats ─────────────────────────\n");
    let _ = writeln!(
        out,
        "  Days w/ {unit:<6}: {} / {}   ({}%)",
        st.days_written, st.last_day, st.pct
    );
    let _ = writeln!(
        out,
        "  Total        : {}",
        calendar::fmt_money(st.total, cur)
    );
    if st.days_written > 0 {
        let avg = st.total / st.days_written as u64;
        let avg = calendar::fmt_money(avg, cur);
        let _ = writeln!(out, "  Avg / day    : {avg}");
    }
    let _ = writeln!(out, "  Longest run  : {} days", st.longest_run);
    let _ = writeln!(out, "  Current run  : {} days", st.current_run);
    if st.best_day > 0 {
        let mon = NaiveDate::from_ymd_opt(y, m, st.best_day)
            .expect("best_day in-month")
            .format("%b");
        let _ = writeln!(
            out,
            "  Biggest day  : {} {}   ({})",
            mon,
            st.best_day,
            calendar::fmt_money(st.best_size, cur)
        );
    }
}

/// The year spend Stats block (money-formatted; reworded from `plc stat`).
fn push_year_spend(out: &mut String, st: &YearStats, y: i32, unit: &str, cur: &str) {
    out.push_str("\n  ── Year stats ───────────────────────────\n");
    let _ = writeln!(
        out,
        "  Days w/ {unit:<6}: {} / {}   ({}%)",
        st.days_written, st.total_days, st.pct
    );
    let _ = writeln!(
        out,
        "  Total        : {}",
        calendar::fmt_money(st.total, cur)
    );
    if st.days_written > 0 {
        let avg = st.total / st.days_written as u64;
        let _ = writeln!(out, "  Avg / day    : {}", calendar::fmt_money(avg, cur));
    }
    let _ = writeln!(out, "  Longest run  : {} days", st.longest_run);
    let _ = writeln!(out, "  Current run  : {} days", st.current_run);
    if st.best_month > 0 {
        let name = NaiveDate::from_ymd_opt(y, st.best_month, 1)
            .unwrap()
            .format("%B")
            .to_string();
        let _ = writeln!(
            out,
            "  Biggest month: {name:<9} ({})",
            calendar::fmt_money(st.best_month_total, cur)
        );
    }
    if st.best_day_month > 0 {
        let mon = NaiveDate::from_ymd_opt(y, st.best_day_month, st.best_day_dom)
            .unwrap()
            .format("%b");
        let _ = writeln!(
            out,
            "  Biggest day  : {} {}   ({})",
            mon,
            st.best_day_dom,
            calendar::fmt_money(st.best_size, cur)
        );
    }
}

/// `plc ledger report`: aggregate the matching `+ledger` transactions.
fn report(palace: &Palace, args: ReportArgs) -> Result<String, String> {
    let filter = build_filter(&args)?;
    let root = palace.root().join(LEDGER);
    ledger::report(&root, &resolved_currency(palace), &filter)
}

/// `plc ledger reg`: chronological register of the matching transactions.
fn reg(palace: &Palace, args: ReportArgs) -> Result<String, String> {
    let filter = build_filter(&args)?;
    let root = palace.root().join(LEDGER);
    ledger::register(&root, &resolved_currency(palace), &filter)
}

/// `plc ledger balance` (alias `bal`): short net-worth + account snapshot with the
/// most recent transactions.
fn balance(palace: &Palace, args: BalanceArgs) -> Result<String, String> {
    let filter = build_filter(&args.filter)?;
    let root = palace.root().join(LEDGER);
    ledger::balance(&root, &resolved_currency(palace), &filter, args.recent)
}

/// Build a [`Filter`] from the shared report/register flags.
fn build_filter(args: &ReportArgs) -> Result<Filter, String> {
    let state = if args.cleared {
        Some(State::Cleared)
    } else if args.pending {
        Some(State::Pending)
    } else {
        None
    };
    let (since, until) = date_range(args)?;
    Ok(Filter {
        state,
        patterns: args.patterns.iter().map(|p| p.to_lowercase()).collect(),
        since,
        until,
        depth: args.depth,
    })
}

/// Resolve the date, else `--since`/`--until`, into an inclusive range.
fn date_range(args: &ReportArgs) -> Result<(Option<NaiveDate>, Option<NaiveDate>), String> {
    if !args.date.is_empty() {
        let today = Local::now().date_naive();
        let scope = when::parse(&args.date, today)
            .map_err(|e| format!("ledger: {e}"))?;
        let (first, last) = scope.span();
        return Ok((Some(first), Some(last)));
    }
    let parse = |o: &Option<String>| match o {
        Some(s) => ymd(s)
            .map(Some)
            .ok_or_else(|| format!("ledger: invalid date (want YYYY-MM-DD): {s}")),
        None => Ok(None),
    };
    Ok((parse(&args.since)?, parse(&args.until)?))
}

/// Ledger location `(subdir, filename)` for a given day under [`LEDGER`].
fn ledger_location(date: NaiveDate) -> (String, String) {
    (
        format!(
            "{LEDGER}/{:04}/{:02}",
            date.year(),
            date.month()
        ),
        format!(
            "{:04}-{:02}-{:02}+ledger.md",
            date.year(),
            date.month(),
            date.day()
        ),
    )
}

/// Recent-transaction log file inside the vault's machine state dir.
const LOG: &str = "last-transactions";
/// Cap the log at this many records so it can't grow without bound.
const LOG_CAP: usize = 200;

/// One logged add: the ledger file (vault-relative) and its rendered entry block.
struct LogRecord {
    path: String,
    entry: String,
}

/// Rebuild the state dir's `last-transactions` from the ledgers and return
/// the records (oldest→newest). Always current and self-creating: this is the
/// single point that keeps the cache in sync, called on every add / last /
/// undo so the file never goes stale or missing. `ledger::recent_entries`
/// returns paths relative to [`LEDGER`]; we store them vault-relative.
fn sync_log(palace: &Palace) -> Result<Vec<LogRecord>, String> {
    let entries = ledger::recent_entries(
        &palace.root().join(LEDGER),
        &resolved_currency(palace),
        LOG_CAP,
    )?;
    let records: Vec<LogRecord> = entries
        .into_iter()
        .map(|(rel, t)| LogRecord {
            path: format!("{LEDGER}/{rel}"),
            entry: ledger::format_entry(&t),
        })
        .collect();
    write_log(palace, &records)?;
    Ok(records)
}

fn render_log(records: &[LogRecord]) -> String {
    let mut out = String::new();
    for r in records {
        out.push_str(&format!("==== {}\n{}\n", r.path, r.entry));
    }
    out
}

fn write_log(palace: &Palace, records: &[LogRecord]) -> Result<(), String> {
    let err = |e: std::io::Error| format!("ledger: {e}");
    let dir = palace.state_dir()?;
    std::fs::create_dir_all(&dir).map_err(err)?;
    let log = dir.join(LOG);
    adopt_legacy_log(palace, &log)?;
    std::fs::write(&log, render_log(records)).map_err(err)
}

/// Move the log older plc kept in the vault's `.plc` dir to `log`.
fn adopt_legacy_log(palace: &Palace, log: &Path) -> Result<(), String> {
    let legacy = palace.plc_dir().join(LOG);
    if !legacy.is_file() {
        return Ok(());
    }
    // Every sync rebuilds the log from the ledgers, so a vault copy that
    // would be stale (one is already here) or can't move is just dropped.
    if log.exists() || std::fs::rename(&legacy, log).is_err() {
        std::fs::remove_file(&legacy).map_err(|e| format!("ledger: {e}"))?;
    }
    Ok(())
}

/// `plc ledger last`: the most recent transactions, newest first, from the
/// always-current cache (rebuilt from the ledgers, so it covers all history).
fn last_log(palace: &Palace, args: LastArgs) -> Result<String, String> {
    let records = sync_log(palace)?;
    if records.is_empty() {
        return Ok("\n  (no transactions found)".to_string());
    }
    let shown = args.recent.min(records.len());
    let mut out = vec![
        String::new(),
        format!("  Recent — {shown} of {} transaction(s)", records.len()),
        String::new(),
    ];
    for r in records.iter().rev().take(args.recent) {
        out.extend(r.entry.lines().map(|l| format!("  {l}")));
        out.push(String::new());
    }
    Ok(out.join("\n").trim_end().to_string())
}

/// Ids in the order `add` wrote them, newest last: the history `undo` pops.
/// Kept apart from the `last` cache, which is ordered by transaction date.
const ADDED: &str = "added";

fn read_added(palace: &Palace) -> Result<Vec<String>, String> {
    let path = palace.state_dir()?.join(ADDED);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(text.lines().map(str::to_string).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("ledger: {}: {e}", path.display())),
    }
}

fn write_added(palace: &Palace, ids: &[String]) -> Result<(), String> {
    let dir = palace.state_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("ledger: {e}"))?;
    let keep = &ids[ids.len().saturating_sub(LOG_CAP)..];
    let text: String = keep.iter().map(|id| format!("{id}\n")).collect();
    std::fs::write(dir.join(ADDED), text).map_err(|e| format!("ledger: {e}"))
}

/// `plc ledger undo`: remove the transaction most recently written by `add`,
/// skipping ids that `rm`/`undo` have already removed.
fn undo(palace: &Palace) -> Result<String, String> {
    let root = palace.root().join(LEDGER);
    let cur = resolved_currency(palace);
    let mut added = read_added(palace)?;
    while let Some(id) = added.pop() {
        let found = ledger::find_by_id(&root, &cur, &id)?
            .into_iter()
            .find(|(_, t)| t.id.as_deref() == Some(id.as_str()));
        let Some((rel, txn)) = found else { continue };
        let removed = ledger::format_entry(&txn);
        if !ledger::rewrite_txn(&root.join(&rel), &cur, ledger::Match::Id(&id), None)? {
            return Err(format!("ledger undo: id ^{id} vanished from {LEDGER}/{rel}"));
        }
        write_added(palace, &added)?;
        let _ = sync_log(palace);
        return Ok(format!("undid (removed from {LEDGER}/{rel}):\n{removed}"));
    }
    write_added(palace, &added)?;
    Err("ledger undo: nothing to undo — no transaction from `ledger add` remains".to_string())
}

/// `plc ledger rm <ID>`: delete the transaction with that `^id` (a unique prefix,
/// git-style) from its ledger. The general form of `undo` — any transaction, not
/// just the newest.
fn rm(palace: &Palace, args: RmArgs) -> Result<String, String> {
    let root = palace.root().join(LEDGER);
    let cur = currency_from(&Settings::load(palace.root()));
    let (rel, txn) = resolve_one(&root, &cur, &args.id)?;
    let full_id = txn
        .id
        .clone()
        .ok_or_else(|| "ledger rm: matched transaction has no id".to_string())?;
    let removed = ledger::format_entry(&txn);
    if !ledger::rewrite_txn(&root.join(&rel), &cur, ledger::Match::Id(&full_id), None)? {
        return Err(format!(
            "ledger rm: id ^{full_id} vanished from {LEDGER}/{rel}"
        ));
    }
    let _ = sync_log(palace);
    Ok(format!("removed (from {LEDGER}/{rel}):\n{removed}"))
}

/// `plc ledger check --mark`: append a checkpoint asserting every non-zero
/// account balance as of now, recorded for `undo` like an add.
fn mark_balances(palace: &Palace, cur: &str) -> Result<String, String> {
    let root = palace.root().join(LEDGER);
    let now = Local::now().fixed_offset();
    let mut taken = ledger::all_ids(&root, cur)?;
    let mut added = read_added(palace)?;
    let (subdir, filename) = ledger_location(now.date_naive());
    let mut marked = Vec::new();
    for ((currency, account), minor) in ledger::balances_at(&root, cur, now)? {
        if minor == 0 {
            continue;
        }
        let mut t = Transaction {
            id: None,
            amount: 0,
            currency,
            kind: Kind::Assertion,
            account,
            other: None,
            assert: Some(minor),
            date: Some(now),
            state: State::Uncleared,
            projects: Vec::new(),
            split: Vec::new(),
            memo: "checkpoint".to_string(),
        };
        let id = ledger::unique_txn_id(&t, &taken);
        taken.insert(id.clone());
        t.id = Some(id.clone());
        let entry = ledger::format_entry(&t);
        note::append_line(palace.root(), &subdir, &filename, "ledger", &entry)
            .map_err(|e| format!("ledger check --mark: {e}"))?;
        added.push(id);
        marked.push(format!("  marked  {}", entry.lines().next().unwrap_or_default()));
    }
    write_added(palace, &added)?;
    let _ = sync_log(palace);
    if marked.is_empty() {
        return Ok("  nothing to mark — every account is at zero".to_string());
    }
    Ok(marked.join("\n"))
}

/// Resolve an id prefix to exactly one `(relpath, transaction)`, erroring on no
/// match or an ambiguous one. Shared by `edit` and `rm`.
fn resolve_one(
    root: &std::path::Path,
    cur: &str,
    prefix: &str,
) -> Result<(String, Transaction), String> {
    let prefix = prefix.strip_prefix('^').unwrap_or(prefix);
    let matches = ledger::find_by_id(root, cur, prefix)?;
    if matches.is_empty() {
        return Err(format!("ledger: no transaction with id ^{prefix}"));
    }
    if matches.len() > 1 {
        let mut lines = vec![format!(
            "ledger: ambiguous id ^{prefix} — matches {}:",
            matches.len()
        )];
        lines.extend(
            matches
                .iter()
                .map(|(p, t)| format!("  ^{}  {p}", t.id.as_deref().unwrap_or("?"))),
        );
        return Err(lines.join("\n"));
    }
    Ok(matches.into_iter().next().unwrap())
}

/// Bare `plc ledger`: seed today's ledger (if new) and print its path.
fn seed_today(palace: &Palace) -> Result<String, String> {
    let (subdir, filename) = ledger_location(Local::now().date_naive());
    note::ensure_note(
        palace.root(),
        &subdir,
        &filename,
        "ledger",
        None,
        None,
        &NoteOpts::default(),
    )
    .map(|p| p.display().to_string())
    .map_err(|e| format!("ledger: {e}"))
}

/// `plc ledger add`: build the transaction and append it to its day's ledger — the
/// transaction's own date (from `--date`, else today), so a back-dated entry
/// lands in the correct `YYYY-MM-DD+ledger.md`, not today's.
fn add(palace: &Palace, args: AddArgs) -> Result<String, String> {
    let mut settings = Settings::load(palace.root());
    let default_cur = currency_from(&settings);
    let declare_new = args.new;
    let txn = build_txn(
        args,
        Local::now().fixed_offset(),
        &default_cur,
        &settings.accounts,
    )?;

    // Typo guard: reject an account/category not in a non-empty declared set,
    // unless `-n` declares it now. Empty sets → no check (fresh-vault default).
    let (accts, cats) = used_names(&txn);
    guard_declared(palace, &mut settings, &accts, &cats, declare_new)?;
    let mut txn = txn;
    let taken = ledger::all_ids(&palace.root().join(LEDGER), &default_cur)?;
    txn.id = Some(ledger::unique_txn_id(&txn, &taken));

    let day = txn
        .date
        .map_or_else(|| Local::now().date_naive(), |d| d.date_naive());
    let entry = ledger::format_entry(&txn);
    let (subdir, filename) = ledger_location(day);
    let path = note::append_line(palace.root(), &subdir, &filename, "ledger", &entry)
        .map_err(|e| format!("ledger: {e}"))?;
    if let Some(id) = &txn.id {
        let mut added = read_added(palace)?;
        added.push(id.clone());
        write_added(palace, &added)?;
    }
    let _ = sync_log(palace); // keep the recent cache current (best-effort)
                              // The path (first token, for the shell) plus the new transaction's ^id, so
                              // it can be fed straight to `plc ledger edit`/`rm` without a lookup.
    Ok(match &txn.id {
        Some(id) => format!("{} \n Transaction id: ^{id}", path.display()),
        None => path.display().to_string(),
    })
}

/// `plc ledger edit <ID>`: locate a transaction by its `^id` and either print its
/// `path:line` (no flags — for an editor to open) or apply the field edits in
/// place (keeping the frozen id). A day-changing `--date` moves the entry to the
/// right day's ledger file.
fn edit(palace: &Palace, args: EditArgs) -> Result<String, String> {
    let cur = currency_from(&Settings::load(palace.root()));
    let root = palace.root().join(LEDGER);
    let (relpath, old) = resolve_one(&root, &cur, &args.id)?;
    let full_id = old
        .id
        .clone()
        .ok_or_else(|| "ledger edit: matched transaction has no id".to_string())?;
    let oldpath = root.join(&relpath);

    // No field flags → locate mode: print `path:line` for the shell to open.
    if !has_edits(&args) {
        let line = head_line_number(&oldpath, &full_id)?;
        return Ok(format!("{}:{}", oldpath.display(), line));
    }

    let edited = apply_edits(old.clone(), &args)?;
    if !ledger::can_replace(&oldpath, &cur, &full_id, &edited)? {
        let line = head_line_number(&oldpath, &full_id)?;
        return Err(format!(
            "ledger edit: plc can't write this entry as it reads it, edit it \
             by hand: {}:{line}",
            oldpath.display()
        ));
    }
    let (accts, cats) = introduced_names(&old, &edited);
    guard_declared(palace, &mut Settings::load(palace.root()), &accts, &cats, false)?;

    // A `--date` onto a different day moves the entry to that day's ledger file.
    let old_day = rel_file_day(&relpath);
    let new_day = edited.date.map(|d| d.date_naive());
    if let (Some(o), Some(n)) = (old_day, new_day) {
        if o != n {
            // Write the moved copy first: a failure then leaves a duplicate to
            // remove, never a lost entry.
            let (subdir, filename) = ledger_location(n);
            let entry = ledger::format_entry(&edited);
            let path = note::append_line(palace.root(), &subdir, &filename, "ledger", &entry)
                .map_err(|e| format!("ledger edit: {e}"))?;
            if !ledger::rewrite_txn(&oldpath, &cur, ledger::Match::Id(&full_id), None)? {
                return Err(format!(
                    "ledger edit: id ^{full_id} vanished from {relpath}"
                ));
            }
            let _ = sync_log(palace);
            return Ok(path.display().to_string());
        }
    }

    // In place: rewrite the entry in its current file.
    if !ledger::rewrite_txn(&oldpath, &cur, ledger::Match::Id(&full_id), Some(&edited))? {
        return Err(format!(
            "ledger edit: id ^{full_id} vanished from {relpath}"
        ));
    }
    let _ = sync_log(palace);
    Ok(oldpath.display().to_string())
}

/// Whether any field-editing flag was passed (as opposed to a bare locate).
fn has_edits(a: &EditArgs) -> bool {
    a.amount.is_some()
        || a.memo.is_some()
        || a.account.is_some()
        || a.category.is_some()
        || a.to.is_some()
        || a.income
        || a.expense
        || a.currency.is_some()
        || !a.project.is_empty()
        || a.no_projects
        || a.date.is_some()
        || a.cleared
        || a.pending
        || a.uncleared
        || a.assert.is_some()
        || a.no_assert
}

/// Apply the requested field edits to `t`, returning the edited transaction. The
/// `^id` is left untouched (a frozen handle survives an edit).
fn apply_edits(mut t: Transaction, a: &EditArgs) -> Result<Transaction, String> {
    let moves_money = a.amount.is_some() || a.category.is_some() || a.to.is_some();
    if matches!(t.kind, Kind::Assertion) && (moves_money || a.income || a.expense) {
        return Err("ledger edit: a balance assertion has no amount, category or \
                    direction — change its balance with --assert"
            .to_string());
    }
    if matches!(t.kind, Kind::Transfer) && (a.income || a.expense) && a.category.is_none() {
        return Err("ledger edit: a transfer has no direction — give -c CATEGORY \
                    to make it an expense or income"
            .to_string());
    }
    // A split's amount is the sum of its legs; changing it here would unbalance
    // the book, so refuse (edit the legs in the file, or undo and re-add).
    if !t.split.is_empty() && a.amount.is_some() {
        return Err("ledger edit: cannot change a split's amount — edit its legs in the file, or undo + re-add".to_string());
    }
    if let Some(s) = &a.amount {
        t.amount = positive_amount("amount", s)?;
    }
    if let Some(m) = &a.memo {
        t.memo = m.trim().to_string();
    }
    if let Some(acc) = &a.account {
        t.account = link_name("account", acc)?;
    }
    if let Some(c) = a.currency.as_deref().filter(|c| !c.trim().is_empty()) {
        t.currency = valid_currency(c)?;
    }
    // Kind / counterpart: --to makes a transfer, --category an expense/income.
    if let Some(dest) = &a.to {
        t.kind = Kind::Transfer;
        t.other = Some(link_name("account", dest)?);
        t.split.clear();
    } else if let Some(cat) = &a.category {
        if matches!(t.kind, Kind::Transfer) {
            t.kind = Kind::Expense; // a category can't hang off a transfer
        }
        t.other = Some(link_name("category", cat)?);
        t.split.clear();
    }
    if a.income {
        t.kind = Kind::Income;
    } else if a.expense {
        t.kind = Kind::Expense;
    }
    if a.no_projects {
        t.projects.clear();
    } else if !a.project.is_empty() {
        t.projects = a
            .project
            .iter()
            .map(|p| link_name("project", p))
            .collect::<Result<Vec<_>, _>>()?;
    }
    if let Some(d) = &a.date {
        t.date = Some(match (ymd(d), t.date) {
            (Some(day), Some(old)) => at_local(day.and_time(old.time())).unwrap_or(old),
            _ => parse_when(d)?,
        });
    }
    if a.cleared {
        t.state = State::Cleared;
    } else if a.pending {
        t.state = State::Pending;
    } else if a.uncleared {
        t.state = State::Uncleared;
    }
    if a.no_assert {
        t.assert = None;
    } else if let Some(s) = &a.assert {
        t.assert = Some(parse_balance(s)?);
    }

    // A transaction must move between distinct buckets (mirrors `build_txn`).
    let clashes = t.other.as_deref() == Some(t.account.as_str())
        || t.split.iter().any(|(c, _)| c == &t.account);
    if clashes {
        return Err(if matches!(t.kind, Kind::Transfer) {
            format!(
                "ledger edit: source and destination are the same account (@{})",
                t.account
            )
        } else {
            format!(
                "ledger edit: @{0} and #{0} are the same name — use distinct names",
                t.account
            )
        });
    }
    Ok(t)
}

/// The 1-based line number of the `$` head line carrying `^full_id` in `path`.
fn head_line_number(path: &std::path::Path, full_id: &str) -> Result<usize, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("ledger edit: {}: {e}", path.display()))?;
    let needle = format!("^{full_id}");
    content
        .lines()
        .position(|l| l.trim_start().starts_with('$') && l.contains(&needle))
        .map(|i| i + 1)
        .ok_or_else(|| format!("ledger edit: id ^{full_id} not found in {}", path.display()))
}

/// The day encoded in a ledger's `…/YYYY-MM-DD+ledger.md` relative path.
fn rel_file_day(rel: &str) -> Option<NaiveDate> {
    let base = rel.rsplit('/').next()?;
    NaiveDate::parse_from_str(base.get(..10)?, "%Y-%m-%d").ok()
}

/// The names `new` uses that `old` did not, as `(accounts, categories)`: what
/// an edit brings in, so legacy names already on the entry pass unchecked.
fn introduced_names(old: &Transaction, new: &Transaction) -> (Vec<String>, Vec<String>) {
    let (old_accts, old_cats) = used_names(old);
    let (accts, cats) = used_names(new);
    let fresh = |names: Vec<String>, had: &[String]| -> Vec<String> {
        names.into_iter().filter(|n| !had.contains(n)).collect()
    };
    (fresh(accts, &old_accts), fresh(cats, &old_cats))
}

/// The account(s) and category(ies) a transaction actually uses.
fn used_names(txn: &Transaction) -> (Vec<String>, Vec<String>) {
    let mut accts = vec![txn.account.clone()];
    let mut cats = Vec::new();
    match txn.kind {
        Kind::Transfer => accts.extend(txn.other.clone()),
        _ if !txn.split.is_empty() => cats.extend(txn.split.iter().map(|(c, _)| c.clone())),
        _ => cats.extend(txn.other.clone()),
    }
    (accts, cats)
}

/// Reject an account/category absent from a *non-empty* declared set. With
/// `declare_new`, add the unknown names to the config and proceed instead.
fn guard_declared(
    palace: &Palace,
    settings: &mut Settings,
    accts: &[String],
    cats: &[String],
    declare_new: bool,
) -> Result<(), String> {
    let crossed: Vec<String> = accts
        .iter()
        .filter(|a| settings.categories.contains(a))
        .map(|a| format!("  @{a} is a declared category"))
        .chain(
            cats.iter()
                .filter(|c| settings.accounts.contains(c))
                .map(|c| format!("  #{c} is a declared account")),
        )
        .collect();
    if !crossed.is_empty() {
        let head = "ledger: a name can't be both an account and a category:".to_string();
        return Err(std::iter::once(head).chain(crossed).collect::<Vec<_>>().join("\n"));
    }
    let missing = |used: &[String], declared: &[String]| -> Vec<String> {
        if declared.is_empty() {
            return Vec::new(); // no declarations yet → nothing to enforce
        }
        used.iter()
            .filter(|n| !declared.contains(n))
            .cloned()
            .collect()
    };
    let bad_accts = missing(accts, &settings.accounts);
    let bad_cats = missing(cats, &settings.categories);
    if bad_accts.is_empty() && bad_cats.is_empty() {
        return Ok(());
    }
    if declare_new {
        for a in &bad_accts {
            declare(&mut settings.accounts, a);
        }
        for c in &bad_cats {
            declare(&mut settings.categories, c);
        }
        return settings.save(palace.root());
    }
    let mut lines = vec![
        "ledger: undeclared name(s) — declare them (or `add -n` declares on the fly):"
            .to_string(),
    ];
    lines.extend(
        bad_accts
            .iter()
            .map(|a| format!("  @{a}  (plc ledger account -a {a} --physical)")),
    );
    lines.extend(
        bad_cats
            .iter()
            .map(|c| format!("  #{c}  (plc ledger account -a {c} --ephemeral)")),
    );
    Err(lines.join("\n"))
}

/// Insert `name` into a sorted, de-duplicated declared list.
fn declare(list: &mut Vec<String>, name: &str) {
    if let Err(pos) = list.binary_search(&name.to_string()) {
        list.insert(pos, name.to_string());
    }
}

/// The kind selected by `--physical`/`--ephemeral`, or `None` when neither is
/// given (bare list / import-both).
fn declare_kind(args: &AccountArgs) -> Option<Decl> {
    match (args.physical, args.ephemeral) {
        (true, _) => Some(Decl::Account),
        (_, true) => Some(Decl::Category),
        _ => None,
    }
}

/// `plc ledger account` (alias `acc`): one command for both accounts
/// (`--physical`) and categories (`--ephemeral`). Bare lists everything; `-a`
/// adds NAME(s), `-d` deletes, `-r` renames; `--import` seeds from used names.
fn account_cmd(palace: &Palace, args: AccountArgs) -> Result<String, String> {
    let mut settings = Settings::load(palace.root());
    let kind = declare_kind(&args);

    // Rename OLD → NEW across every ledger and the config.
    if !args.rename.is_empty() {
        let kind = kind.ok_or_else(|| {
            "ledger account: say which kind — --physical (account) or --ephemeral (category)"
                .to_string()
        })?;
        return apply_rename(
            palace,
            &mut settings,
            kind,
            &args.rename[0],
            &args.rename[1],
        );
    }

    // Names given but no action → tell the user which flag to use.
    if !args.names.is_empty() && !args.add && !args.delete {
        return Err(
            "ledger account: use -a/--add to add or -d/--delete to remove the named entries"
                .to_string(),
        );
    }

    if args.add || args.delete {
        let kind = kind.ok_or_else(|| {
            "ledger account: say which kind — --physical (account) or --ephemeral (category)"
                .to_string()
        })?;
        if args.names.is_empty() {
            let verb = if args.delete { "delete" } else { "add" };
            return Err(format!("ledger account: no names given to {verb}"));
        }
        let names: Vec<String> = args
            .names
            .iter()
            .map(|n| link_name(kind.label(), n))
            .collect::<Result<_, _>>()?;
        // A name can't be both an account and a category (checked when adding).
        if args.add {
            let other = match kind {
                Decl::Account => &settings.categories,
                Decl::Category => &settings.accounts,
            };
            let clash: Vec<&String> = names.iter().filter(|n| other.contains(n)).collect();
            if !clash.is_empty() {
                let other_kind = match kind {
                    Decl::Account => "a category",
                    Decl::Category => "an account",
                };
                return Err(format!(
                    "ledger account: already declared as {other_kind}: {} — a name can't be both @ and #",
                    clash.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        let list = pick(&mut settings, kind);
        if args.delete {
            list.retain(|n| !names.contains(n));
        } else {
            names.iter().for_each(|n| declare(list, n));
        }
        settings.save(palace.root())?;
        let verb = if args.delete { "deleted" } else { "added" };
        return Ok(format!(
            "{verb} {} {}: {}",
            names.len(),
            kind.plural(),
            names.join(", ")
        ));
    }

    if args.import {
        let root = palace.root().join(LEDGER);
        let (used_accts, used_cats) = ledger::names(&root, &currency_from(&settings))?;
        let mut done = Vec::new();
        for k in kind.map_or(vec![Decl::Account, Decl::Category], |k| vec![k]) {
            let used = match k {
                Decl::Account => &used_accts,
                Decl::Category => &used_cats,
            };
            let before = pick(&mut settings, k).len();
            used.iter().for_each(|n| declare(pick(&mut settings, k), n));
            done.push(format!(
                "{} {}",
                pick(&mut settings, k).len() - before,
                k.plural()
            ));
        }
        settings.save(palace.root())?;
        return Ok(format!("imported {} from ledgers", done.join(", ")));
    }

    // Bare (or kind-filtered): list.
    Ok(match kind {
        Some(k) => list_kind(&settings, k),
        None => format!(
            "{}\n{}",
            list_kind(&settings, Decl::Account),
            list_kind(&settings, Decl::Category)
        ),
    })
}

/// Rename `old`→`new` (of `kind`) across every ledger *and* the declared config,
/// keeping each transaction's frozen `^id`. Rejects a `new` already taken by the
/// other kind, and a rename that touches nothing.
fn apply_rename(
    palace: &Palace,
    settings: &mut Settings,
    kind: Decl,
    old: &str,
    new: &str,
) -> Result<String, String> {
    let old = normalize_name(old);
    let new = link_name(kind.label(), new)?;
    let sigil = kind.sigil();
    if old == new {
        return Err(format!(
            "ledger account: {sigil}{old} and {sigil}{new} are the same name"
        ));
    }
    // A name can't be both an account and a category.
    let other = match kind {
        Decl::Account => &settings.categories,
        Decl::Category => &settings.accounts,
    };
    if other.contains(&new) {
        let other_kind = match kind {
            Decl::Account => "a category",
            Decl::Category => "an account",
        };
        return Err(format!(
            "ledger account: {sigil}{new} is already {other_kind} — a name can't be both @ and #"
        ));
    }

    let root = palace.root().join(LEDGER);
    let cur = currency_from(settings);
    let changed = ledger::rename_name(&root, &cur, matches!(kind, Decl::Account), &old, &new)?;

    // Rename in the declared vocabulary too (if present).
    let list = pick(settings, kind);
    let declared = list.iter().any(|n| n == &old);
    if declared {
        list.retain(|n| n != &old);
        declare(list, &new);
    }
    if changed == 0 && !declared {
        return Err(format!("ledger account: nothing named {sigil}{old}"));
    }
    settings.save(palace.root())?;
    let _ = sync_log(palace);
    Ok(format!(
        "renamed {sigil}{old} → {sigil}{new} ({changed} transaction(s))"
    ))
}

/// Render one declared set as a titled block (or an empty-state hint).
fn list_kind(settings: &Settings, kind: Decl) -> String {
    let list = match kind {
        Decl::Account => &settings.accounts,
        Decl::Category => &settings.categories,
    };
    let (plural, sigil, flag) = (kind.plural(), kind.sigil(), kind.flag());
    if list.is_empty() {
        return format!("{plural}: (none — add with `plc ledger account -a NAME {flag}`)");
    }
    let names: Vec<String> = list.iter().map(|n| format!("  {sigil}{n}")).collect();
    format!("{plural}:\n{}", names.join("\n"))
}

/// Split `used` names against a `declared` set: `(undeclared, unused)` —
/// names used but never declared, and names declared but never used.
fn diff_names(used: &[String], declared: &[String]) -> (Vec<String>, Vec<String>) {
    let undeclared = used
        .iter()
        .filter(|n| !declared.contains(n))
        .cloned()
        .collect();
    let unused = declared
        .iter()
        .filter(|n| !used.contains(n))
        .cloned()
        .collect();
    (undeclared, unused)
}

/// The ledger health section of `plc doctor`: compare the config against the
/// names actually used in the ledgers, report anything off, and propose (or,
/// with `--fix`, apply) repairs.
///
/// The ledgers have to be in place first: with some elsewhere, the names
/// only those use would pass for unused. A run that moves some only says
/// what else it found: nobody could have read that before asking for it.
pub fn doctor(palace: &Palace, fix: bool) -> Result<String, String> {
    let config = config::doctor(palace.root(), fix)?;
    let (placed, moved) = place::doctor(palace.root(), fix)?;
    if place::check(palace.root()).is_err() {
        return Ok([config, placed].concat());
    }
    Ok([config, placed, audit(palace, fix && !moved)?].concat())
}

fn audit(palace: &Palace, fix: bool) -> Result<String, String> {
    let mut settings = Settings::load(palace.root());
    let config = rc::tilde(&Settings::path(palace.root()));
    let current = currency_from(&settings);
    if ledger::currency_code(&current).as_ref() != Some(&current) {
        // Each repair that writes an entry would write it in there, and no
        // report could read that one again.
        return Ok(format!(
            "\n  Doctor — {config} vs the ledgers\n\n  \
             ! the default currency `{current}` is no code such as EUR, so\n      \
             nothing is repaired: mend $PLC_CURRENCY, or currency in\n      \
             {config}\n"
        ));
    }
    let root = palace.root().join(LEDGER);
    let (used_accts, used_cats) = ledger::names(&root, &currency_from(&settings))?;

    let mut findings: Vec<String> = Vec::new();
    let mut fixable = 0usize; // problems `--fix` can repair
    let mut fixed: Vec<String> = Vec::new();

    // A name declared as both an account and a category (can't auto-fix — which
    // side is right is your call).
    let both: Vec<String> = settings
        .accounts
        .iter()
        .filter(|a| settings.categories.contains(*a))
        .cloned()
        .collect();
    if !both.is_empty() {
        findings.push(format!(
            "  ! {} name(s) declared as both @ and #:",
            both.len()
        ));
        findings.extend(both.iter().map(|n| {
            format!("      {n}  (drop one: plc ledger account -d {n} --physical | --ephemeral)")
        }));
    }

    for (kind, used) in [(Decl::Account, &used_accts), (Decl::Category, &used_cats)] {
        let declared = pick(&mut settings, kind).clone();
        let (sigil, flag, plural) = (kind.sigil(), kind.flag(), kind.plural());
        if declared.is_empty() {
            if !used.is_empty() {
                findings.push(format!(
                    "  · {plural}: guard off ({} used, none declared) — `plc ledger account --import {flag}` to enable",
                    used.len()
                ));
            }
            continue;
        }
        let (undeclared, unused) = diff_names(used, &declared);
        if !undeclared.is_empty() {
            fixable += undeclared.len();
            findings.push(format!(
                "  ! {} {plural} used but not declared:",
                undeclared.len()
            ));
            findings.extend(
                undeclared
                    .iter()
                    .map(|n| format!("      {sigil}{n}  (plc ledger account -a {n} {flag})")),
            );
            if fix {
                undeclared
                    .iter()
                    .for_each(|n| declare(pick(&mut settings, kind), n));
                fixed.push(format!("declared {} {plural}", undeclared.len()));
            }
        }
        if !unused.is_empty() {
            findings.push(format!(
                "  ! {} {plural} declared but never used (typo/stale?):",
                unused.len()
            ));
            findings.extend(
                unused
                    .iter()
                    .map(|n| format!("      {sigil}{n}  (plc ledger account -d {n} {flag})")),
            );
        }
    }

    // No default currency pinned in the config (relying on PLC_CURRENCY/EUR).
    if settings.currency.is_none() {
        let current = currency_from(&settings);
        // Pinning another would change what an amount without one means.
        let is_read_as_current = ledger::has_bare(&root)?;
        let dominant = match is_read_as_current {
            true => Some(current),
            false => ledger::currencies(&root, &current)?
                .into_iter()
                .max_by_key(|(c, n)| (*n, *c == current))
                .map(|(c, _)| c),
        };
        match dominant {
            Some(c) => {
                fixable += 1;
                let why = match is_read_as_current {
                    true => "amounts without one are read as",
                    false => "ledgers use",
                };
                findings.push(format!(
                    "  ! no default currency in {config} — {why} {c}"
                ));
                findings.push(format!(
                    "      set it: add `currency = {c}` (or `plc doctor --fix`)"
                ));
                if fix {
                    settings.currency = Some(c.clone());
                    fixed.push(format!("set currency = {c}"));
                }
            }
            None => findings.push(format!(
                "  · no default currency in {config} (defaults to EUR)"
            )),
        }
    }

    // Transactions with no stable `^id` (pre-id ledgers). `--fix` backfills a
    // frozen content-hash id onto each; the write happens inside `backfill_ids`.
    let cur = currency_from(&settings);
    let missing = ledger::backfill_ids(&root, &cur, fix)?;
    if missing > 0 {
        fixable += missing;
        findings.push(format!("  ! {missing} transaction(s) missing a stable id"));
        findings.push("      assign them: plc doctor --fix (frozen git-style ^id)".to_string());
        if fix {
            fixed.push(format!("assigned {missing} transaction id(s)"));
        }
    }

    // Two transactions sharing an id — a handle should be unique (not auto-fixable;
    // edit one so it re-seeds). Runs after any backfill above, so it also catches
    // ids just assigned to genuinely identical entries.
    let dups = ledger::duplicate_ids(&root, &cur)?;
    if !dups.is_empty() {
        findings.push(format!(
            "  ! {} duplicate transaction id(s) — edit one so it re-seeds:",
            dups.len()
        ));
        findings.extend(dups.iter().map(|id| format!("      ^{id}")));
    }

    // Ledgers not in canonical form — e.g. old redundant zero-amount assertions
    // that `fmt` rewrites to the clean `@acct = X` checkpoint line.
    if !ledger::fmt(&root, &cur, true)?.contains("already formatted") {
        fixable += 1;
        findings.push(
            "  ! some ledgers aren't canonically formatted (e.g. old `[[ ]]` names)"
                .to_string(),
        );
        findings.push("      clean them: plc ledger fmt".to_string());
        if fix {
            ledger::fmt(&root, &cur, false)?;
            fixed.push("reformatted ledgers (plc ledger fmt)".to_string());
        }
    }

    if findings.is_empty() {
        return Ok("\n  Doctor — all good  OK".to_string());
    }
    let mut out = vec![
        String::new(),
        format!("  Doctor — {config} vs the ledgers"),
        String::new(),
    ];
    out.extend(findings);
    out.push(String::new());
    if fix {
        if !fixed.is_empty() {
            settings.save(palace.root())?;
            out.push(format!("  fixed: {}", fixed.join("; ")));
        } else {
            out.push("  nothing auto-fixable; the items above need a manual call".to_string());
        }
    } else if fixable > 0 {
        out.push(
            "  run `plc doctor --fix` to apply the safe repairs \
             (import undeclared, set currency)"
                .to_string(),
        );
    }
    Ok(out.join("\n"))
}

/// The declared list for a kind (mutable borrow of the right settings field).
fn pick(settings: &mut Settings, kind: Decl) -> &mut Vec<String> {
    match kind {
        Decl::Account => &mut settings.accounts,
        Decl::Category => &mut settings.categories,
    }
}

/// Build a [`Transaction`] from `add` args. `now` is the default timestamp used
/// when `--date` is absent (injected so tests are deterministic).
/// `declared_accounts` disambiguates a bare `-T` target (account vs category).
fn build_txn(
    args: AddArgs,
    now: DateTime<FixedOffset>,
    default_currency: &str,
    declared_accounts: &[String],
) -> Result<Transaction, String> {
    let raw = args
        .currency
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| default_currency.to_string());
    let currency = valid_currency(&raw)?;

    let date = Some(match args.date.as_deref() {
        Some(s) => parse_when(s)?,
        None => now,
    });
    let state = if args.cleared {
        State::Cleared
    } else if args.pending {
        State::Pending
    } else {
        State::Uncleared
    };
    let projects = args
        .project
        .iter()
        .map(|p| link_name("project", p))
        .collect::<Result<Vec<_>, _>>()?;

    // A balance assertion (`--assert`): the AMOUNT is the asserted balance, and
    // the result is an amount-less checkpoint on the account (no category).
    if args.assert {
        let account = args
            .account
            .as_deref()
            .ok_or("ledger add: --assert needs an account — pass -a ACCOUNT")?;
        let account = link_name("account", account)?;
        let mut txn = Transaction {
            id: None,
            amount: 0,
            currency,
            kind: Kind::Assertion,
            account,
            other: None,
            assert: Some(parse_balance(need_amount(&args.amount)?)?),
            date,
            state,
            projects,
            split: Vec::new(),
            memo: args.memo.join(" "),
        };
        txn.id = Some(ledger::txn_id(&txn));
        return Ok(txn);
    }

    // The core shape (account / kind / category-or-dest / assertion) comes either
    // from the symbolic `-T` spec or from the individual flags.
    let mut split = Vec::new();
    let (account, kind, other, assert) = if let Some(spec) = &args.txn {
        let s = parse_txn_spec(spec, declared_accounts)?;
        (s.account, s.kind, s.other, s.assert)
    } else {
        let account = args
            .account
            .as_deref()
            .ok_or("ledger add: need an account — pass -a ACCOUNT or -T SPEC")?;
        let account = link_name("account", account)?;
        let (kind, other) = match (args.to, args.category, args.income) {
            (Some(dest), _, _) => (Kind::Transfer, Some(link_name("account", &dest)?)),
            (None, cat, income) => {
                let kind = if income { Kind::Income } else { Kind::Expense };
                (kind, cat.map(|c| link_name("category", &c)).transpose()?)
            }
        };
        // Split legs (if any) distribute `amount` across categories; they must
        // sum to it, and the single `other` category is dropped.
        let amount = positive_amount("amount", need_amount(&args.amount)?)?;
        split = parse_splits(&args.split)?;
        if !split.is_empty() {
            let sum: i64 = split.iter().map(|(_, a)| a).sum();
            if sum != amount {
                return Err(format!(
                    "ledger: split legs sum to {sum} minor units, not the stated total {amount}"
                ));
            }
        }
        // A standalone assertion is created earlier (via `--assert`); a normal
        // transaction carries no inline assertion.
        let other = if split.is_empty() { other } else { None };
        (account, kind, other, None)
    };

    // A transaction must move between *different* buckets. The account can't also
    // be its counterpart — not as a transfer destination, and not as a category
    // (a name may not be both `@` and `#` within one transaction).
    let clashes =
        other.as_deref() == Some(account.as_str()) || split.iter().any(|(c, _)| c == &account);
    if clashes {
        return Err(if matches!(kind, Kind::Transfer) {
            format!("ledger: source and destination are the same account (@{account})")
        } else {
            format!("ledger: @{account} and #{account} are the same name — use distinct names")
        });
    }

    // A `-T "acct = N"` assertion carries no transaction amount, so a word
    // clap put in AMOUNT belongs to the memo — unless it is a number.
    let mut memo = args.memo;
    let amount = match (kind, args.amount) {
        (Kind::Assertion, Some(word)) if ledger::eval_amount(&word).is_some() => {
            return Err(format!(
                "ledger add: -T \"A = N\" carries the balance — drop the AMOUNT ({word})"
            ));
        }
        (Kind::Assertion, word) => {
            memo.splice(0..0, word);
            0
        }
        (_, amount) => positive_amount("amount", need_amount(&amount)?)?,
    };

    let mut txn = Transaction {
        id: None,
        amount,
        currency,
        kind,
        account,
        other,
        assert,
        date,
        state,
        projects,
        split,
        memo: memo.join(" "),
    };
    // Seed the frozen content-hash id now, so every added transaction is written
    // with a stable `^id` handle. `now` is injected, so this is deterministic.
    txn.id = Some(ledger::txn_id(&txn));
    Ok(txn)
}

/// The core of a transaction parsed from a `-T` spec.
struct TxnShape {
    account: String,
    kind: Kind,
    other: Option<String>,
    assert: Option<i64>,
}

/// Parse a symbolic `-T` spec into a transaction shape. The arrow shows the flow
/// of money and either side may be the account — the kind is derived from which
/// side is an account vs a category:
///   `src -> dst` / `dst <- src`  money flows src → dst
///     account → category = expense · category → account = income
///     account → account   = transfer
///   `A = N`  assert A's balance is N (no flow)
/// A name is an account when written `@name` (or bare and declared), a category
/// when `#name` (or bare and not declared).
fn parse_txn_spec(spec: &str, accounts: &[String]) -> Result<TxnShape, String> {
    if let Some((l, r)) = spec.split_once('=') {
        let assert = parse_balance(r.trim())?;
        return Ok(TxnShape {
            account: spec_account(l)?,
            kind: Kind::Assertion,
            other: None,
            assert: Some(assert),
        });
    }
    // Reduce both arrows to a directed (src → dst) flow.
    let (src, dst) = if let Some((l, r)) = spec.split_once("->") {
        (l, r)
    } else if let Some((l, r)) = spec.split_once("<-") {
        (r, l)
    } else {
        return Err(format!(
            "ledger add: -T wants `A -> B`, `B <- A`, or `A = N`; got: {spec}"
        ));
    };
    let (src_acct, src) = classify_target(src, accounts)?;
    let (dst_acct, dst) = classify_target(dst, accounts)?;
    match (src_acct, dst_acct) {
        (true, true) => Ok(TxnShape {
            account: src,
            kind: Kind::Transfer,
            other: Some(dst),
            assert: None,
        }),
        (true, false) => Ok(TxnShape {
            account: src,
            kind: Kind::Expense,
            other: Some(dst),
            assert: None,
        }),
        (false, true) => Ok(TxnShape {
            account: dst,
            kind: Kind::Income,
            other: Some(src),
            assert: None,
        }),
        (false, false) => Err(format!(
            "ledger add: -T needs an account (declared, or `@name`) in `{spec}`"
        )),
    }
}

/// The left-hand account of a `-T` spec: drop an optional `@`, validate, normalize.
fn spec_account(s: &str) -> Result<String, String> {
    let t = s.trim();
    let t = t.strip_prefix('@').unwrap_or(t).trim();
    link_name("account", t)
}

/// Classify a `-T` target as `(is_account, normalized_name)`: `@name` forces an
/// account, `#name` a category, and a bare name is an account iff it is declared.
fn classify_target(s: &str, accounts: &[String]) -> Result<(bool, String), String> {
    let t = s.trim();
    if let Some(x) = t.strip_prefix('@') {
        return Ok((true, link_name("account", x)?));
    }
    if let Some(x) = t.strip_prefix('#') {
        return Ok((false, link_name("category", x)?));
    }
    let name = link_name("name", t)?;
    let is_acct = accounts.contains(&name);
    Ok((is_acct, name))
}

/// Parse `--split CAT=AMOUNT` args into `(normalized category, minor units)`.
fn parse_splits(args: &[String]) -> Result<Vec<(String, i64)>, String> {
    args.iter()
        .map(|s| {
            let (cat, amt) = s
                .split_once('=')
                .ok_or_else(|| format!("ledger: --split wants CAT=AMOUNT, got: {s}"))?;
            let cat = link_name("split category", cat)?;
            let amount = positive_amount("split amount", amt)?;
            Ok((cat, amount))
        })
        .collect()
}

/// A currency code the ledger parser reads back (2–5 letters, uppercased).
fn valid_currency(s: &str) -> Result<String, String> {
    ledger::currency_code(s)
        .ok_or_else(|| format!("ledger: invalid currency (want 2–5 letters, e.g. EUR): {s}"))
}

/// The AMOUNT positional, which every form but `-T "A = N"` requires.
fn need_amount(amount: &Option<String>) -> Result<&str, String> {
    amount
        .as_deref()
        .ok_or_else(|| "ledger add: need an AMOUNT".to_string())
}

/// Evaluate an amount expression that must come out above zero; the direction
/// of a transaction comes from its kind, never from a sign.
fn positive_amount(label: &str, s: &str) -> Result<i64, String> {
    match ledger::eval_amount(s) {
        Some(minor) if minor > 0 => Ok(minor),
        Some(_) => Err(format!("ledger: {label} must be positive: {s}")),
        None => Err(format!("ledger: invalid {label}: {s}")),
    }
}

/// Parse a signed balance for `--assert` into minor units.
fn parse_balance(s: &str) -> Result<i64, String> {
    let s = s.trim();
    let (neg, mag) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let minor = ledger::amount_to_minor(mag)
        .ok_or_else(|| format!("ledger: invalid assert balance: {s}"))?;
    Ok(if neg { -minor } else { minor })
}

/// Parse a `--date` value: a full `YYYY-MM-DD HH:MM:SS ±ZZZZ` timestamp, or a
/// bare `YYYY-MM-DD` taken as that day at local midnight.
fn parse_when(s: &str) -> Result<DateTime<FixedOffset>, String> {
    let s = s.trim();
    let dated = s.get(..10).and_then(ymd).is_some();
    if let Some(dt) = DateTime::parse_from_str(s, TIMESTAMP_FMT).ok().filter(|_| dated) {
        return Ok(dt);
    }
    if let Some(d) = ymd(s) {
        if let Some(dt) = d.and_hms_opt(0, 0, 0).and_then(at_local) {
            return Ok(dt);
        }
    }
    Err(format!(
        "ledger: invalid date (want YYYY-MM-DD or full timestamp): {s}"
    ))
}

/// A strict `YYYY-MM-DD` (four-digit year, zero-padded); chrono's `%Y` alone
/// would also take `26-07-05` as the year 26.
fn ymd(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    let shape = s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-';
    shape.then(|| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).flatten()
}

/// A local wall-clock time as an instant; `None` in a DST gap or overlap.
fn at_local(naive: chrono::NaiveDateTime) -> Option<DateTime<FixedOffset>> {
    match Local.from_local_datetime(&naive) {
        LocalResult::Single(dt) => Some(dt.fixed_offset()),
        _ => None,
    }
}

/// A validated link name in the normalized form the file stores.
fn link_name(label: &str, raw: &str) -> Result<String, String> {
    clean_link(label, raw).map(|n| normalize_name(&n))
}

/// Validate a value destined for a link: non-blank and free of the
/// brackets/newline that would break the link (mirrors the global `--tag` check).
fn clean_link(label: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("ledger: {label} must not be blank"));
    }
    if trimmed.contains(['[', ']', '\n']) {
        return Err(format!(
            "ledger: {label} must not contain brackets or newlines: {trimmed}"
        ));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_args() -> AddArgs {
        AddArgs {
            amount: Some("4.50".into()),
            memo: vec!["Blue".into(), "Bottle".into()],
            account: Some("cash".into()),
            txn: None,
            category: Some("coffee".into()),
            split: vec![],
            to: None,
            income: false,
            currency: Some("EUR".into()),
            project: vec![],
            date: None,
            cleared: false,
            pending: false,
            new: false,
            assert: false,
        }
    }

    /// A fixed "now" so `build_txn`'s default stamp is deterministic in tests.
    fn now() -> DateTime<FixedOffset> {
        DateTime::parse_from_str("2026-07-19 11:28:22 +0200", TIMESTAMP_FMT).unwrap()
    }

    #[test]
    fn txn_spec_shapes() {
        let accts = vec!["revolut".to_string(), "cash".to_string()];
        let build = |spec: &str| {
            let mut a = add_args();
            (a.account, a.category, a.txn) = (None, None, Some(spec.to_string()));
            if spec.contains('=') {
                a.amount = None;
            }
            build_txn(a, now(), "EUR", &accts).unwrap()
        };
        // income: revolut <- salary
        let t = build("revolut <- salary");
        assert_eq!(
            (t.kind, t.account.as_str(), t.other.as_deref()),
            (Kind::Income, "revolut", Some("salary"))
        );
        // expense: target is an undeclared category
        let t = build("revolut -> food/out");
        assert_eq!(
            (t.kind, t.account.as_str(), t.other.as_deref()),
            (Kind::Expense, "revolut", Some("food/out"))
        );
        // transfer: target is a declared account
        let t = build("revolut -> cash");
        assert_eq!(
            (t.kind, t.account.as_str(), t.other.as_deref()),
            (Kind::Transfer, "revolut", Some("cash"))
        );
        // `@` forces a transfer even when undeclared
        let t = build("revolut -> @wallet");
        assert_eq!(t.kind, Kind::Transfer);
        assert_eq!(t.other.as_deref(), Some("wallet"));
        // associative: the account may sit on either side of the arrow
        let t = build("taxi <- revolut"); // category <- account == revolut -> taxi
        assert_eq!(
            (t.kind, t.account.as_str(), t.other.as_deref()),
            (Kind::Expense, "revolut", Some("taxi"))
        );
        let t = build("salary -> revolut"); // category -> account == revolut <- salary
        assert_eq!(
            (t.kind, t.account.as_str(), t.other.as_deref()),
            (Kind::Income, "revolut", Some("salary"))
        );
        // assertion: revolut = 2300
        let t = build("revolut = 2300");
        assert_eq!((t.account.as_str(), t.assert), ("revolut", Some(230000)));
        // two categories → no account → error
        let mut a = add_args();
        (a.account, a.category, a.txn) = (None, None, Some("taxi <- food".to_string()));
        assert!(build_txn(a, now(), "EUR", &accts).is_err());
    }

    #[test]
    fn rejects_transfer_to_same_account() {
        // via -T
        let mut a = add_args();
        (a.account, a.category, a.txn) = (None, None, Some("revolut -> revolut".to_string()));
        assert!(build_txn(a, now(), "EUR", &["revolut".to_string()]).is_err());
        // via flags
        let mut a = add_args();
        (a.account, a.category, a.to) = (Some("cash".into()), None, Some("cash".into()));
        assert!(build_txn(a, now(), "EUR", &[]).is_err());
    }

    #[test]
    fn flag_names_are_normalized_before_checks() {
        let mut a = add_args();
        (a.account, a.category) = (Some("Cash|wallet".into()), Some("Food/Out".into()));
        let t = build_txn(a, now(), "EUR", &[]).unwrap();
        assert_eq!((t.account.as_str(), t.other.as_deref()), ("cash", Some("food/out")));
        for (acct, cat) in [("Cash", "cash"), ("x|y", "x")] {
            let mut a = add_args();
            (a.account, a.category) = (Some(acct.into()), Some(cat.into()));
            assert!(build_txn(a, now(), "EUR", &[]).is_err(), "{acct} vs {cat}");
        }
        let mut a = add_args();
        (a.account, a.category, a.to) = (Some("Bnp".into()), None, Some("bnp".into()));
        assert!(build_txn(a, now(), "EUR", &[]).is_err());
    }

    #[test]
    fn rejects_account_and_category_same_name() {
        // expense with @revolut and #revolut
        let mut a = add_args();
        (a.account, a.category) = (Some("revolut".into()), Some("revolut".into()));
        assert!(build_txn(a, now(), "EUR", &[]).is_err());
        // forced via -T (#revolut category on an @revolut account)
        let mut a = add_args();
        (a.account, a.category, a.txn) = (None, None, Some("revolut -> #revolut".to_string()));
        assert!(build_txn(a, now(), "EUR", &["revolut".to_string()]).is_err());
        // a split leg sharing the account name
        let mut a = add_args();
        (a.account, a.category, a.amount, a.split) = (
            Some("cash".into()),
            None,
            Some("10".into()),
            vec!["cash=10".into()],
        );
        assert!(build_txn(a, now(), "EUR", &[]).is_err());
    }

    #[test]
    fn used_names_by_kind() {
        // Expense: account + category.
        let t = build_txn(add_args(), now(), "EUR", &[]).unwrap();
        assert_eq!(used_names(&t), (vec!["cash".into()], vec!["coffee".into()]));

        // Transfer: two accounts, no category.
        let mut a = add_args();
        (a.to, a.category) = (Some("savings".into()), None);
        let t = build_txn(a, now(), "EUR", &[]).unwrap();
        assert_eq!(
            used_names(&t),
            (vec!["cash".into(), "savings".into()], vec![])
        );

        // Split: account + each leg category.
        let mut a = add_args();
        (a.amount, a.category, a.split) =
            (Some("90".into()), None, vec!["food=60".into(), "tax=30".into()]);
        let t = build_txn(a, now(), "EUR", &[]).unwrap();
        assert_eq!(
            used_names(&t),
            (vec!["cash".into()], vec!["food".into(), "tax".into()])
        );
    }

    #[test]
    fn render_log_formats_records() {
        let recs = vec![
            LogRecord {
                path: "a/b+ledger.md".into(),
                entry: "$ -4.50 EUR  @cash #coffee\n    coffee".into(),
            },
            LogRecord {
                path: "a/c+ledger.md".into(),
                entry: "$ -11.00 EUR  @revolut #food/out".into(),
            },
        ];
        assert_eq!(
            render_log(&recs),
            "==== a/b+ledger.md\n$ -4.50 EUR  @cash #coffee\n    coffee\n\
             ==== a/c+ledger.md\n$ -11.00 EUR  @revolut #food/out\n"
        );
    }

    #[test]
    fn diff_names_splits_undeclared_and_unused() {
        let used = vec![
            "cash".to_string(),
            "revolut".to_string(),
            "cofee".to_string(),
        ];
        let declared = vec![
            "cash".to_string(),
            "revolut".to_string(),
            "rent".to_string(),
        ];
        let (undeclared, unused) = diff_names(&used, &declared);
        assert_eq!(undeclared, vec!["cofee".to_string()]); // used, not declared
        assert_eq!(unused, vec!["rent".to_string()]); // declared, not used
    }

    #[test]
    fn declare_inserts_sorted_and_dedups() {
        let mut list = vec![];
        declare(&mut list, "rent");
        declare(&mut list, "food");
        declare(&mut list, "rent"); // dup ignored
        assert_eq!(list, vec!["food".to_string(), "rent".to_string()]);
    }

    #[test]
    fn maps_expense_args() {
        let t = build_txn(add_args(), now(), "EUR", &[]).unwrap();
        assert_eq!(t.kind, Kind::Expense);
        assert_eq!(
            (t.amount, t.account.as_str(), t.other.as_deref()),
            (450, "cash", Some("coffee"))
        );
        assert_eq!(t.memo, "Blue Bottle");
        assert_eq!(t.date, Some(now())); // stamped by default
        assert_eq!(t.state, State::Uncleared);
    }

    #[test]
    fn maps_income_args() {
        let mut a = add_args();
        a.income = true;
        a.category = Some("salary".into());
        a.amount = Some("2400".into());
        let t = build_txn(a, now(), "EUR", &[]).unwrap();
        assert_eq!(t.kind, Kind::Income);
        assert_eq!(t.amount, 240000);
        assert_eq!(t.other.as_deref(), Some("salary"));
    }

    #[test]
    fn maps_transfer_args() {
        let mut a = add_args();
        a.category = None;
        a.to = Some("checking".into());
        a.amount = Some("200".into());
        let t = build_txn(a, now(), "EUR", &[]).unwrap();
        assert_eq!(t.kind, Kind::Transfer);
        assert_eq!(
            (t.account.as_str(), t.other.as_deref()),
            ("cash", Some("checking"))
        );
    }

    #[test]
    fn projects_normalized_slash_preserved() {
        let mut a = add_args();
        a.project = vec!["Japan-Trip/Work".into()];
        assert_eq!(
            build_txn(a, now(), "EUR", &[]).unwrap().projects,
            vec!["japan-trip/work"]
        );
    }

    #[test]
    fn date_flag_overrides_now_and_sets_state() {
        let mut a = add_args();
        a.date = Some("2026-07-15".into()); // date-only → that day at local midnight
        a.cleared = true;
        let t = build_txn(a, now(), "EUR", &[]).unwrap();
        assert_eq!(t.state, State::Cleared);
        assert_ne!(t.date, Some(now()));
        assert_eq!(t.date.unwrap().format("%Y-%m-%d").to_string(), "2026-07-15");
    }

    #[test]
    fn rejects_bracket_in_account() {
        let mut a = add_args();
        a.account = Some("ca[sh".into());
        assert!(build_txn(a, now(), "EUR", &[]).is_err());
    }

    #[test]
    fn split_legs_distribute_and_must_sum() {
        let mut a = add_args();
        a.amount = Some("90".into());
        a.category = None;
        a.memo = vec!["Costco".into()];
        a.split = vec!["food=60".into(), "household=25".into(), "tax=5".into()];
        let t = build_txn(a, now(), "EUR", &[]).unwrap();
        assert_eq!(t.amount, 9000);
        assert_eq!(t.other, None);
        assert_eq!(
            t.split,
            vec![
                ("food".into(), 6000),
                ("household".into(), 2500),
                ("tax".into(), 500)
            ]
        );

        // Legs that don't sum to the total are rejected.
        let mut bad = add_args();
        bad.amount = Some("90".into());
        bad.category = None;
        bad.split = vec!["food=60".into(), "tax=5".into()];
        assert!(build_txn(bad, now(), "EUR", &[]).is_err());
    }

    #[test]
    fn assert_flag_builds_a_checkpoint_from_the_amount() {
        // `--assert` turns the AMOUNT into the asserted balance: an amount-less,
        // category-less checkpoint on the account.
        let mut a = add_args();
        a.assert = true;
        a.amount = Some("-12.00".into());
        a.category = None;
        let t = build_txn(a, now(), "EUR", &[]).unwrap();
        assert_eq!(t.kind, Kind::Assertion);
        assert_eq!(
            (t.amount, t.assert, t.other.as_deref()),
            (0, Some(-1200), None)
        );
    }

    #[test]
    fn txn_spec_assertion_is_a_checkpoint() {
        let mut a = add_args();
        (a.account, a.category, a.txn) = (None, None, Some("revolut = 2300".into()));
        a.amount = None;
        let t = build_txn(a, now(), "EUR", &["revolut".to_string()]).unwrap();
        assert_eq!(t.kind, Kind::Assertion);
        assert_eq!((t.amount, t.assert), (0, Some(230000)));
    }

    #[test]
    fn currency_must_be_a_code_the_parser_reads_back() {
        for cur in ["e", "eur1", "e u", "EURODOLLAR"] {
            let mut a = add_args();
            a.currency = Some(cur.into());
            let err = build_txn(a, now(), "EUR", &[]).unwrap_err();
            assert!(err.contains("invalid currency"), "{cur}: {err}");
        }
        let mut a = add_args();
        a.currency = None;
        assert!(build_txn(a, now(), "e1", &[]).is_err(), "bad default");
        let mut a = add_args();
        a.currency = Some(" usd ".into());
        assert_eq!(build_txn(a, now(), "EUR", &[]).unwrap().currency, "USD");
        let mut e = edit_args("x");
        e.currency = Some("e1".into());
        let base = build_txn(add_args(), now(), "EUR", &[]).unwrap();
        assert!(apply_edits(base, &e).unwrap_err().contains("invalid currency"));
    }

    #[test]
    fn txn_spec_assertion_takes_no_amount() {
        let spec = |amount: Option<&str>, memo: &[&str]| {
            let mut a = add_args();
            (a.account, a.category) = (None, None);
            a.txn = Some("revolut = 2300".into());
            a.amount = amount.map(str::to_string);
            a.memo = memo.iter().map(|w| w.to_string()).collect();
            build_txn(a, now(), "EUR", &["revolut".to_string()])
        };
        let t = spec(None, &[]).unwrap();
        assert_eq!((t.kind, t.assert, t.memo.as_str()), (Kind::Assertion, Some(230000), ""));
        // clap hands the first word to AMOUNT; it is memo here.
        assert_eq!(spec(Some("balance"), &["check"]).unwrap().memo, "balance check");
        let err = spec(Some("0"), &["check"]).unwrap_err();
        assert!(err.contains("drop the AMOUNT"), "{err}");

        let mut a = add_args();
        a.amount = None;
        assert!(build_txn(a, now(), "EUR", &[]).unwrap_err().contains("need an AMOUNT"));
        let mut a = add_args();
        (a.amount, a.assert, a.category) = (None, true, None);
        assert!(build_txn(a, now(), "EUR", &[]).unwrap_err().contains("need an AMOUNT"));
    }

    #[test]
    fn rejects_amounts_that_are_not_positive() {
        for amount in ["0", "-5", "2-5", "0.004"] {
            let mut a = add_args();
            a.amount = Some(amount.into());
            let err = build_txn(a, now(), "EUR", &[]).unwrap_err();
            assert!(err.contains("must be positive"), "{amount}: {err}");
        }
        let mut a = add_args();
        a.amount = Some("100".into());
        a.category = None;
        a.split = vec!["a=110".into(), "b=-10".into()];
        assert!(build_txn(a, now(), "EUR", &[]).unwrap_err().contains("positive"));
        let mut e = edit_args("x");
        e.amount = Some("-40".into());
        let base = build_txn(add_args(), now(), "EUR", &[]).unwrap();
        assert!(apply_edits(base, &e).unwrap_err().contains("positive"));
    }

    #[test]
    fn rejects_invalid_date() {
        for d in ["18/07/2026", "26-07-05", "26-07-05 10:00:00 +0200", "2026-7-5"] {
            let mut a = add_args();
            a.date = Some(d.into());
            assert!(build_txn(a, now(), "EUR", &[]).is_err(), "{d}");
        }
        assert_eq!(ymd("2026-07-05"), NaiveDate::from_ymd_opt(2026, 7, 5));
        assert_eq!(ymd("26-07-05"), None);
    }

    #[test]
    fn long_entry_wraps_when_added() {
        // Tags and memo drop to continuation lines (the head keeps the
        // accounting); every continuation line stays within the 79-col budget.
        let mut a = add_args();
        a.memo = vec!["latte".into()];
        a.project = vec![
            "japan-trip/leisure".into(),
            "work".into(),
            "reimbursable".into(),
        ];
        let entry = ledger::format_entry(&build_txn(a, now(), "EUR", &[]).unwrap());
        assert!(entry.contains('\n'), "should wrap: {entry}");
        for line in entry.lines().skip(1) {
            assert!(line.chars().count() <= 79, "continuation over 79: {line}");
        }
    }

    /// A bare `EditArgs` (locate mode); tests flip individual fields on.
    fn edit_args(id: &str) -> EditArgs {
        EditArgs {
            id: id.into(),
            amount: None,
            memo: None,
            account: None,
            category: None,
            to: None,
            income: false,
            expense: false,
            currency: None,
            project: vec![],
            no_projects: false,
            date: None,
            cleared: false,
            pending: false,
            uncleared: false,
            assert: None,
            no_assert: false,
        }
    }

    #[test]
    fn has_edits_distinguishes_locate_from_edit() {
        assert!(!has_edits(&edit_args("abc"))); // bare → locate
        let mut a = edit_args("abc");
        a.cleared = true;
        assert!(has_edits(&a));
    }

    #[test]
    fn edit_changes_fields_and_freezes_id() {
        let base = build_txn(add_args(), now(), "EUR", &[]).unwrap(); // expense @cash #coffee
        let id = base.id.clone();
        assert!(id.is_some(), "add stamps an id");
        let mut a = edit_args("x");
        a.amount = Some("12.50".into());
        a.memo = Some("team lunch".into());
        a.cleared = true;
        let t = apply_edits(base, &a).unwrap();
        assert_eq!(
            (t.amount, t.memo.as_str(), t.state),
            (1250, "team lunch", State::Cleared)
        );
        assert_eq!(t.kind, Kind::Expense); // unchanged
        assert_eq!(t.id, id); // the frozen handle survives the edit
    }

    #[test]
    fn edit_switches_direction() {
        let base = build_txn(add_args(), now(), "EUR", &[]).unwrap();
        let mut a = edit_args("x");
        a.to = Some("savings".into());
        let t = apply_edits(base.clone(), &a).unwrap();
        assert_eq!(
            (t.kind, t.other.as_deref()),
            (Kind::Transfer, Some("savings"))
        );

        let mut a = edit_args("x");
        a.income = true;
        assert_eq!(apply_edits(base, &a).unwrap().kind, Kind::Income);
    }

    #[test]
    fn edit_refuses_fields_the_kind_cannot_carry() {
        let mut aa = add_args();
        (aa.category, aa.to) = (None, Some("savings".into()));
        let transfer = build_txn(aa, now(), "EUR", &[]).unwrap();
        for flip in [(true, false), (false, true)] {
            let mut a = edit_args("x");
            (a.income, a.expense) = flip;
            let err = apply_edits(transfer.clone(), &a).unwrap_err();
            assert!(err.contains("transfer has no direction"), "{err}");
        }
        let mut a = edit_args("x");
        (a.category, a.income) = (Some("salary".into()), true);
        let t = apply_edits(transfer, &a).unwrap();
        assert_eq!((t.kind, t.other.as_deref()), (Kind::Income, Some("salary")));

        let mut aa = add_args();
        (aa.assert, aa.category, aa.amount) = (true, None, Some("50".into()));
        let check = build_txn(aa, now(), "EUR", &[]).unwrap();
        let edits: [fn(&mut EditArgs); 5] = [
            |a| a.amount = Some("20".into()),
            |a| a.category = Some("food".into()),
            |a| a.to = Some("bnp".into()),
            |a| a.income = true,
            |a| a.expense = true,
        ];
        for set in edits {
            let mut a = edit_args("x");
            set(&mut a);
            let err = apply_edits(check.clone(), &a).unwrap_err();
            assert!(err.contains("balance assertion"), "{err}");
        }
        let mut a = edit_args("x");
        a.assert = Some("60".into());
        assert_eq!(apply_edits(check, &a).unwrap().assert, Some(6000));
    }

    #[test]
    fn edit_to_a_bare_date_keeps_the_time_of_day() {
        let base = build_txn(add_args(), now(), "EUR", &[]).unwrap();
        let mut a = edit_args("x");
        a.date = Some("2026-08-03".into());
        let moved = apply_edits(base.clone(), &a).unwrap().date.unwrap();
        let old = base.date.unwrap();
        assert_eq!(moved.date_naive().to_string(), "2026-08-03");
        assert_eq!(moved.time(), old.time());
        a.date = Some("2026-08-03 09:00:00 +0200".into());
        let exact = apply_edits(base, &a).unwrap().date.unwrap();
        assert_eq!(exact.to_rfc3339(), "2026-08-03T09:00:00+02:00");
    }

    #[test]
    fn edit_guards_only_the_names_it_introduces() {
        let old = build_txn(add_args(), now(), "EUR", &[]).unwrap();
        let mut a = edit_args("x");
        a.memo = Some("renamed memo".into());
        let same = apply_edits(old.clone(), &a).unwrap();
        assert_eq!(introduced_names(&old, &same), (vec![], vec![]));
        let mut a = edit_args("x");
        (a.account, a.category) = (Some("bnp".into()), Some("tea".into()));
        let moved = apply_edits(old.clone(), &a).unwrap();
        let names = (vec!["bnp".to_string()], vec!["tea".to_string()]);
        assert_eq!(introduced_names(&old, &moved), names);
    }

    #[test]
    fn edit_rejects_split_amount_and_same_name() {
        // Changing a split's total would unbalance the legs.
        let mut aa = add_args();
        (aa.amount, aa.category, aa.split) =
            (Some("90".into()), None, vec!["food=60".into(), "tax=30".into()]);
        let split = build_txn(aa, now(), "EUR", &[]).unwrap();
        let mut a = edit_args("x");
        a.amount = Some("100".into());
        assert!(apply_edits(split, &a).is_err());

        // @cash and #cash are the same name.
        let base = build_txn(add_args(), now(), "EUR", &[]).unwrap();
        let mut a = edit_args("x");
        a.category = Some("cash".into());
        assert!(apply_edits(base, &a).is_err());
    }
}
