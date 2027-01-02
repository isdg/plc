//! End to end: `plc ledger` report, reg and balance filter with `-g`.

mod common;

use plc_plugin::{doctor_api, API_ENV};

use common::{fail, ok, Home};

#[test]
fn reports_filter_with_grep() {
    let home = Home::with_vault("grep");
    for (amount, memo, account) in
        [("4.50", "coffee", "cash"), ("12", "lunch", "bank")]
    {
        let args = ["add", amount, memo, "-a", account, "-n"];
        ok(home.ledger(&args).args(["-c", "food"]));
    }
    let reg = ok(&mut home.ledger(&["reg", "-g", "coffee"]));
    assert!(reg.contains("Register — 1 transaction(s)"), "{reg}");
    let both = ["reg", "-g", "coffee", "-g", "lunch"];
    assert!(ok(&mut home.ledger(&both)).contains("2 transaction(s)"));
    for cmd in ["report", "reg", "bal"] {
        let err = fail(&mut home.ledger(&[cmd, "coffee"]));
        assert!(err.contains("invalid day: coffee"), "{err}");
    }
}

#[test]
fn reports_take_the_stat_date() {
    let home = Home::with_vault("dates");
    for (day, memo) in [("2026-11-05", "coffee"), ("2026-10-02", "tea")] {
        let args = ["add", "3", memo, "-a", "cash", "-n"];
        ok(home.ledger(&args).args(["-c", "food", "-d", day]));
    }
    let reg = |date: &[&str]| {
        let out = ok(home.ledger(&["reg"]).args(date));
        out.lines().nth(1).unwrap_or_default().to_string()
    };
    assert!(reg(&[]).contains("2 transaction(s)"));
    assert!(reg(&["05", "11", "26"]).contains("1 transaction(s)"));
    assert!(reg(&["-", "10", "26"]).contains("1 transaction(s)"));
    assert!(reg(&["-", "-", "26"]).contains("2 transaction(s)"));
    assert!(reg(&["06", "11", "26"]).contains("0 transaction(s)"));
    let both = ["reg", "-", "11", "26", "--since", "2026-01-01"];
    assert!(fail(&mut home.ledger(&both)).contains("cannot be used with"));
}

#[test]
fn identical_transactions_get_distinct_ids() {
    let home = Home::with_vault("dup-ids");
    let args = ["add", "5", "-a", "cash", "-c", "food", "-n"];
    let id = |out: String| out.rsplit('^').next().unwrap().trim().to_string();
    let a = id(ok(home.ledger(&args).args(["-d", "2026-07-05"])));
    let b = id(ok(home.ledger(&args).args(["-d", "2026-07-05"])));
    assert_ne!(a, b);
    ok(&mut home.ledger(&["rm", &b]));
    ok(&mut home.ledger(&["rm", &a]));
}

#[test]
fn undo_removes_the_last_added_not_the_newest_dated() {
    let home = Home::with_vault("undo-order");
    let add = |memo: &str, date: &[&str]| {
        let args = ["add", "5", memo, "-a", "cash", "-c", "food", "-n"];
        let out = ok(home.ledger(&args).args(date));
        out.rsplit('^').next().unwrap().trim().to_string()
    };
    add("today", &[]);
    let gone = add("gone", &["-d", "2020-02-02"]);
    add("old", &["-d", "2020-01-01"]);
    ok(&mut home.ledger(&["rm", &gone]));
    let memos = || ok(&mut home.ledger(&["reg"]));
    assert!(ok(&mut home.ledger(&["undo"])).contains("old"));
    assert!(memos().contains("today") && !memos().contains("old"));
    assert!(ok(&mut home.ledger(&["undo"])).contains("today"));
    assert!(fail(&mut home.ledger(&["undo"])).contains("nothing to undo"));
}

#[test]
fn ids_are_accepted_with_their_caret() {
    let home = Home::with_vault("caret-id");
    let args = ["add", "5", "-a", "cash", "-c", "food", "-n"];
    let out = ok(&mut home.ledger(&args));
    let id = format!("^{}", out.rsplit('^').next().unwrap().trim());
    ok(&mut home.ledger(&["edit", &id, "--memo", "lunch"]));
    ok(&mut home.ledger(&["rm", &id[..7]]));
    let err = fail(&mut home.ledger(&["rm", &id]));
    assert!(err.contains(&format!("id {id}")) && !err.contains("^^"), "{err}");
}

#[test]
fn fmt_check_fails_when_files_would_change() {
    let home = Home::with_vault("fmt-check");
    let args = ["add", "5", "-a", "cash", "-c", "food", "-n"];
    let path = ok(&mut home.ledger(&args)).split_whitespace().next().unwrap().to_string();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("  @cash", "   @cash")).unwrap();
    let err = fail(&mut home.ledger(&["fmt", "--check"]));
    assert!(err.contains("would reformat"), "{err}");
    ok(&mut home.ledger(&["fmt"]));
    ok(&mut home.ledger(&["fmt", "--check"]));
}

#[test]
fn doctor_reports_unformatted_ledgers() {
    let home = Home::with_vault("doctor-fmt");
    let args = ["add", "5", "-a", "cash", "-c", "food", "-n"];
    let path = ok(&mut home.ledger(&args)).split_whitespace().next().unwrap().to_string();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("  @cash", "   @cash")).unwrap();
    let doctor = |args: &[&str]| {
        ok(home.ledger(args).env(API_ENV, doctor_api()))
    };
    let text = doctor(&[]);
    assert!(text.contains("aren't canonically formatted"), "{text}");
    assert!(text.contains("no default currency"), "{text}");
    let fixed = doctor(&["--fix"]);
    assert!(fixed.contains("fixed: set currency = EUR"), "{fixed}");
    let text = doctor(&[]);
    assert!(!text.contains("  ! "), "{text}");
    assert!(home.path(".plc/palace/ledger.conf").is_file());
    assert!(!home.path("palace/.plc").exists());
}

#[test]
fn help_is_the_page_and_needs_no_vault() {
    let home = Home::new("help");
    let page = include_str!("../src/help/add.txt").trim_end();
    for args in [["add", "-h"], ["add", "--help"], ["help", "add"]] {
        assert_eq!(ok(&mut home.ledger(&args)), page);
    }
}

#[test]
fn errors_are_led_by_the_command_once() {
    let home = Home::with_vault("errors");
    let err = fail(&mut home.ledger(&["rm", "abc"]));
    assert_eq!(err, "ledger: no transaction with id ^abc");
    let err = fail(&mut home.ledger(&["undo"]));
    assert!(err.starts_with("ledger undo: nothing to undo"), "{err}");
    let add = ["add", "1", "x", "-a", "cash", "-x", "v"];
    let err = fail(&mut home.ledger(&add));
    assert!(err.contains("unexpected argument '-x'"), "{err}");
}

#[test]
fn a_declared_account_is_never_declared_as_a_category() {
    let home = Home::with_vault("both-sides");
    ok(&mut home.ledger(&["account", "-a", "cash", "--physical"]));
    ok(&mut home.ledger(&["account", "-a", "food", "--ephemeral"]));
    for flags in [["-a", "bnp", "-c", "cash"], ["-a", "food", "-c", "tea"]] {
        let args = ["add", "1", "x", "-n"];
        let err = fail(home.ledger(&args).args(flags));
        assert!(err.contains("both an account and a category"), "{err}");
    }
    let listed = ok(&mut home.ledger(&["account"]));
    assert!(!listed.contains("bnp") && !listed.contains("tea"), "{listed}");
}

#[test]
fn check_mark_records_current_balances_once_books_pass() {
    let home = Home::with_vault("check-mark");
    let add = |args: &[&str]| ok(home.ledger(&["add", "-n"]).args(args));
    add(&["100", "pay", "-a", "cash", "-c", "salary", "-i", "-d", "2026-07-01"]);
    add(&["10", "lunch", "-a", "cash", "-c", "food", "-d", "2026-07-02"]);
    add(&["30", "atm", "-a", "cash", "--to", "bnp", "-d", "2026-07-03"]);
    add(&["30", "back", "-a", "bnp", "--to", "cash", "-d", "2026-07-04"]);
    let out = ok(&mut home.ledger(&["check", "--mark"]));
    assert!(out.contains("@cash = 90.00 EUR"), "{out}");
    assert!(!out.contains("bnp"), "a zero balance is not marked: {out}");
    assert!(ok(&mut home.ledger(&["check"])).contains("1 balance assertion(s) OK"));

    add(&["1", "-a", "cash", "--assert", "-d", "2026-07-05"]);
    let before = ok(&mut home.ledger(&["reg"]));
    let err = fail(&mut home.ledger(&["check", "--mark"]));
    assert!(err.contains("expected +1.00 EUR"), "{err}");
    assert_eq!(ok(&mut home.ledger(&["reg"])), before, "nothing marked");
    ok(&mut home.ledger(&["undo"]));
    assert!(ok(&mut home.ledger(&["undo"])).contains("checkpoint"));
}

#[test]
fn doctor_pins_the_currency_amounts_are_read_as() {
    let dollars = "$ 2026-07-19 10:00:00 +0200 -7.00 USD  @cash #taxi\n";
    let bare = "$ 2026-07-19 09:00:00 +0200 -5.00  @cash #food\n";
    let euros = "$ 2026-07-17 09:00:00 +0200 +100.00 EUR  @cash #salary\n";
    let checkpoint = "$ 2026-07-18 09:00:00 +0200 @cash = 100.00\n";
    let old_checkpoint = "$ 2026-07-18 09:00:00 +0200 0 @cash = 100.00\n";
    for (n, (text, env, pinned)) in [
        // However many say USD, the one that says nothing is in EUR.
        (format!("{bare}{dollars}{dollars}{dollars}"), None, "EUR"),
        (format!("{bare}{dollars}"), Some("CHF"), "CHF"),
        // A balance says nothing of it either, in both its forms.
        (format!("{euros}{checkpoint}{dollars}{dollars}"), None, "EUR"),
        (format!("{euros}{old_checkpoint}{dollars}{dollars}"), None, "EUR"),
        // With none of those, what is used most is the default.
        (dollars.to_string(), None, "USD"),
    ]
    .into_iter()
    .enumerate()
    {
        let home = Home::with_vault(&format!("pin-{n}"));
        let name = "2026/07/2026-07-19+ledger.md";
        home.write(&format!("palace/notes/management/ledger/{name}"), &text);
        let run = |args: &[&str]| {
            let mut cmd = home.ledger(args);
            cmd.envs(env.map(|currency| ("PLC_CURRENCY", currency)));
            cmd
        };
        let before = ok(&mut run(&["report"]));
        ok(&mut run(&["check"]));
        let fixed = ok(run(&["--fix"]).env(API_ENV, doctor_api()));
        assert!(fixed.contains(&format!("set currency = {pinned}")), "{fixed}");
        assert_eq!(ok(&mut run(&["report"])), before);
        ok(&mut run(&["check"]));
        // And so without the variable, now that it is pinned.
        assert_eq!(ok(&mut home.ledger(&["report"])), before);
    }
}

#[test]
fn doctor_repairs_nothing_in_a_currency_that_is_none() {
    let home = Home::with_vault("no-currency");
    let text = "$ 2026-07-19 09:00:00 +0200 +100.00  @cash #salary\n";
    let rel = "palace/notes/management/ledger/2026/07/2026-07-19+ledger.md";
    let file = home.write(rel, text);
    for currency in ["€", "POINTS", "E1"] {
        let mut doctor = home.ledger(&["--fix"]);
        doctor.env(API_ENV, doctor_api()).env("PLC_CURRENCY", currency);
        let out = ok(&mut doctor);
        let want = format!("the default currency `{currency}` is no code");
        assert!(out.contains(&want), "{out}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        assert!(!home.path(".plc/palace/ledger.conf").exists());
    }
}

#[test]
fn no_rewrite_changes_what_an_entry_says() {
    let home = Home::with_vault("rewrite");
    // A transfer with a leg can be read, but not written.
    let fee = "$ ^aaaaaaaaaaaa 2026-07-19 09:00:00 +0200 100.00 EUR  \
               @bank > @cash\n    #fee 2.00\n";
    let split = "$ 2026-07-19 10:00:00 +0200 -30.00 EUR  @cash\n    \
                 #food 20.00\n    #taxi 10.00\n    = 70.00\n";
    let rel = "palace/notes/management/ledger/2026/07/2026-07-19+ledger.md";
    let bare = fee.replace("^aaaaaaaaaaaa ", "");
    let file = home.write(rel, &format!("{fee}\n{bare}\n{split}"));
    let report = || ok(&mut home.ledger(&["report"]));
    let before = report();
    assert!(before.contains("income   : 0.00"), "{before}");

    ok(&mut home.ledger(&["fmt"]));
    ok(home.ledger(&["--fix"]).env(API_ENV, doctor_api()));
    assert_eq!(report(), before);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with(&format!("{fee}\n{bare}\n")), "{text}");
    assert!(text.ends_with("    #taxi  -10.00 EUR\n    = 70.00\n"), "{text}");
    assert!(ok(&mut home.ledger(&["fmt"])).contains("already formatted"));

    for edit in [["--memo", "x"], ["--date", "2026-07-21"]] {
        let edit = [&["edit", "aaaaaaaaaaaa"][..], &edit].concat();
        let err = fail(&mut home.ledger(&edit));
        assert!(err.contains("edit it by hand: "), "{err}");
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn no_rewrite_loses_what_was_written() {
    let at = "2026-07-19 09:00:00 +0200";
    let split = |legs: &str| {
        format!("$ ^aaaaaaaaaaaa {at} -30.00 EUR  @cash\n{legs}")
    };
    let typo = "$ 2026-07-19 11:00:00 +0200 -5,00 EUR @cash #taxi\n";
    for (n, legs) in [
        "    #food 20.00 pizza with Bob\n    #taxi 10.00\n",
        "    #food 20.00\n    #refund +5.00\n",
        "    #food 20.00 USD\n    #taxi 10.00\n",
        "    #food 20.00\n    #taxi 10.00\n    = 70.00 counted by hand\n",
        "    #food\n    #birthday\n",
        "    #food 20.00 USD\n    #taxi 10.00\n    paid in USD\n",
        "    #food 20.00\n    #refund +5.00\n    got 5.00 back\n",
        "    #food\n    = 70.00 USD\n    EUR to USD\n",
        "    #food 20.00\n    #taxi 10.00\n    = 70.00\n    = 80.00\n",
        "    #food\n    = 70.00 USD\n",
        "    \\o/\n",
    ]
    .iter()
    .enumerate()
    {
        let home = Home::with_vault(&format!("lossy-{n}"));
        let rel = "palace/notes/management/ledger/2026/07/";
        let text = format!("{}{typo}", split(legs));
        let file = home.write(&format!("{rel}2026-07-19+ledger.md"), &text);
        let held = || std::fs::read_to_string(&file).unwrap();
        ok(&mut home.ledger(&["fmt"]));
        ok(home.ledger(&["--fix"]).env(API_ENV, doctor_api()));
        assert_eq!(held(), text);
        for args in [
            &["edit", "aaaaaaaaaaaa", "--cleared"][..],
            &["account", "--physical", "-r", "cash", "wallet"],
        ] {
            let err = fail(&mut home.ledger(args));
            assert!(err.contains("by hand"), "{args:?}: {err}");
            assert_eq!(held(), text, "{args:?}");
        }
        assert!(fail(&mut home.ledger(&["check"])).contains("-5,00"));
        ok(&mut home.ledger(&["rm", "aaaaaaaaaaaa"]));
        assert_eq!(held(), typo);
    }
}

#[test]
fn a_rewrite_keeps_what_is_beside_an_entry() {
    let home = Home::with_vault("beside");
    let at = "2026-07-19 09:00:00 +0200";
    let entry = format!("$ ^aaaaaaaaaaaa {at} -5.00 EUR  @cash #food");
    let rest = format!("account cash\r\n$-4.00 EUR @cash #x\r\n$ -2,00 @y\r\n");
    let rel = "palace/notes/management/ledger/2026/07/2026-07-19+ledger.md";
    let file = home.write(rel, &format!("{entry}\r\n{rest}"));
    ok(&mut home.ledger(&["fmt"]));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with(&format!("{entry}\r\naccount cash\r\n")));
    assert!(!text.replace("\r\n", "").contains('\n'), "{text:?}");
    ok(&mut home.ledger(&["rm", "aaaaaaaaaaaa"]));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("account cash\r\n$-4.00 EUR"), "{text:?}");
    assert!(text.ends_with("$ -2,00 @y\r\n"), "{text:?}");
    let err = fail(&mut home.ledger(&["check"]));
    assert!(err.contains(":2: unparsed $ line: $-4.00 EUR"), "{err}");
}

#[test]
fn a_memo_can_start_with_a_price() {
    let home = Home::with_vault("price");
    let text = "$ ^aaaaaaaaaaaa 2026-07-19 09:00:00 +0200 -30.00 EUR  @cash \
                #food\n    $5 tip to Bob\n    = -30.00\n";
    let rel = "palace/notes/management/ledger/2026/07/2026-07-19+ledger.md";
    let file = home.write(rel, text);
    for _ in 0..2 {
        assert!(ok(&mut home.ledger(&["check"])).contains("1 balance"));
        assert!(ok(&mut home.ledger(&["reg"])).contains("$5 tip to Bob"));
        ok(&mut home.ledger(&["fmt"]));
    }
    ok(&mut home.ledger(&["rm", "aaaaaaaaaaaa"]));
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "");
}

#[test]
fn a_rewrite_takes_each_way_to_say_the_same() {
    let home = Home::with_vault("same");
    let at = "2026-07-19 09:00:00 +0200";
    let text = format!(
        "$ ^aaaaaaaaaaaa {at} -30 EUR @[[cash]] #[[Food]] =70.00\n\n\
         $ ^bbbbbbbbbbbb {at} 5 @cash >@bank\n\n\
         $ ^cccccccccccc {at} -30 @cash\n    #food 20\n    #x 10.0 EUR\n    \
         = 35.00 EUR\n    5 USD = 4.50 EUR\n"
    );
    let rel = "palace/notes/management/ledger/2026/07/2026-07-19+ledger.md";
    let file = home.write(rel, &text);
    let rename = ["account", "--physical", "-r", "cash", "wallet"];
    let said = ok(&mut home.ledger(&rename));
    assert!(said.contains("3 transaction(s)"), "{said}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("cash"), "{text}");
    for part in ["= 70.00 EUR", "> @bank", "#food  -20.00 EUR", "= 35.00\n"] {
        assert!(text.contains(part), "{part}: {text}");
    }
}
