//! End to end: `plc ledger` report, reg and balance filter with `-g`.

mod common;

use common::{fail, ok, Home};

#[test]
fn reports_filter_with_grep() {
    let home = Home::new("ledger-grep");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    for (amount, memo, account) in
        [("4.50", "coffee", "cash"), ("12", "lunch", "bank")]
    {
        let args = ["ledger", "add", amount, memo, "-a", account, "-n"];
        ok(home.plc(&args).args(["-c", "food"]));
    }
    let reg = ok(&mut home.plc(&["ledger", "reg", "-g", "coffee"]));
    assert!(reg.contains("Register — 1 transaction(s)"), "{reg}");
    let both = ["ledger", "reg", "-g", "coffee", "-g", "lunch"];
    assert!(ok(&mut home.plc(&both)).contains("2 transaction(s)"));
    for cmd in ["report", "reg", "bal"] {
        let err = fail(&mut home.plc(&["ledger", cmd, "coffee"]));
        assert!(err.contains("invalid day: coffee"), "{err}");
    }
}

#[test]
fn reports_take_the_stat_date() {
    let home = Home::new("ledger-dates");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    for (day, memo) in [("2026-11-05", "coffee"), ("2026-10-02", "tea")] {
        let args = ["ledger", "add", "3", memo, "-a", "cash", "-n"];
        ok(home.plc(&args).args(["-c", "food", "-d", day]));
    }
    let reg = |date: &[&str]| {
        let out = ok(home.plc(&["ledger", "reg"]).args(date));
        out.lines().nth(1).unwrap_or_default().to_string()
    };
    assert!(reg(&[]).contains("2 transaction(s)"));
    assert!(reg(&["05", "11", "26"]).contains("1 transaction(s)"));
    assert!(reg(&["-", "10", "26"]).contains("1 transaction(s)"));
    assert!(reg(&["-", "-", "26"]).contains("2 transaction(s)"));
    assert!(reg(&["06", "11", "26"]).contains("0 transaction(s)"));
    let both = ["ledger", "reg", "-", "11", "26", "--since", "2026-01-01"];
    assert!(fail(&mut home.plc(&both)).contains("cannot be used with"));
}

#[test]
fn identical_transactions_get_distinct_ids() {
    let home = Home::new("ledger-dup-ids");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    let args = ["ledger", "add", "5", "-a", "cash", "-c", "food", "-n"];
    let id = |out: String| out.rsplit('^').next().unwrap().trim().to_string();
    let a = id(ok(home.plc(&args).args(["-d", "2026-07-05"])));
    let b = id(ok(home.plc(&args).args(["-d", "2026-07-05"])));
    assert_ne!(a, b);
    ok(&mut home.plc(&["ledger", "rm", &b]));
    ok(&mut home.plc(&["ledger", "rm", &a]));
}

#[test]
fn undo_removes_the_last_added_not_the_newest_dated() {
    let home = Home::new("ledger-undo-order");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    let add = |memo: &str, date: &[&str]| {
        let args = ["ledger", "add", "5", memo, "-a", "cash", "-c", "food", "-n"];
        let out = ok(home.plc(&args).args(date));
        out.rsplit('^').next().unwrap().trim().to_string()
    };
    add("today", &[]);
    let gone = add("gone", &["-d", "2020-02-02"]);
    add("old", &["-d", "2020-01-01"]);
    ok(&mut home.plc(&["ledger", "rm", &gone]));
    let memos = || ok(&mut home.plc(&["ledger", "reg"]));
    assert!(ok(&mut home.plc(&["ledger", "undo"])).contains("old"));
    assert!(memos().contains("today") && !memos().contains("old"));
    assert!(ok(&mut home.plc(&["ledger", "undo"])).contains("today"));
    assert!(fail(&mut home.plc(&["ledger", "undo"])).contains("nothing to undo"));
}

#[test]
fn ids_are_accepted_with_their_caret() {
    let home = Home::new("ledger-caret-id");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    let args = ["ledger", "add", "5", "-a", "cash", "-c", "food", "-n"];
    let out = ok(&mut home.plc(&args));
    let id = format!("^{}", out.rsplit('^').next().unwrap().trim());
    ok(&mut home.plc(&["ledger", "edit", &id, "--memo", "lunch"]));
    ok(&mut home.plc(&["ledger", "rm", &id[..7]]));
    let err = fail(&mut home.plc(&["ledger", "rm", &id]));
    assert!(err.contains(&format!("id {id}")) && !err.contains("^^"), "{err}");
}

#[test]
fn fmt_check_fails_when_files_would_change() {
    let home = Home::new("ledger-fmt-check");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    let args = ["ledger", "add", "5", "-a", "cash", "-c", "food", "-n"];
    let path = ok(&mut home.plc(&args)).split_whitespace().next().unwrap().to_string();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("  @[[cash]]", "   @[[cash]]")).unwrap();
    let err = fail(&mut home.plc(&["ledger", "fmt", "--check"]));
    assert!(err.contains("would reformat"), "{err}");
    ok(&mut home.plc(&["ledger", "fmt"]));
    ok(&mut home.plc(&["ledger", "fmt", "--check"]));
}

#[test]
fn doctor_reports_unformatted_ledgers() {
    let home = Home::new("ledger-doctor-fmt");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    let args = ["ledger", "add", "5", "-a", "cash", "-c", "food", "-n"];
    let path = ok(&mut home.plc(&args)).split_whitespace().next().unwrap().to_string();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("  @[[cash]]", "   @[[cash]]")).unwrap();
    let out = home.plc(&["doctor"]).output().unwrap();
    let text = format!("{}{}", common::stdout(&out), common::stderr(&out));
    assert!(text.contains("aren't canonically formatted"), "{text}");
}

#[test]
fn a_declared_account_is_never_declared_as_a_category() {
    let home = Home::new("ledger-both-sides");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    ok(&mut home.plc(&["ledger", "account", "-a", "cash", "--physical"]));
    ok(&mut home.plc(&["ledger", "account", "-a", "food", "--ephemeral"]));
    for flags in [["-a", "bnp", "-c", "cash"], ["-a", "food", "-c", "tea"]] {
        let args = ["ledger", "add", "1", "x", "-n"];
        let err = fail(home.plc(&args).args(flags));
        assert!(err.contains("both an account and a category"), "{err}");
    }
    let listed = ok(&mut home.plc(&["ledger", "account"]));
    assert!(!listed.contains("bnp") && !listed.contains("tea"), "{listed}");
}

#[test]
fn check_mark_records_current_balances_once_books_pass() {
    let home = Home::new("ledger-check-mark");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\n");
    let add = |args: &[&str]| ok(home.plc(&["ledger", "add", "-n"]).args(args));
    add(&["100", "pay", "-a", "cash", "-c", "salary", "-i", "-d", "2026-07-01"]);
    add(&["10", "lunch", "-a", "cash", "-c", "food", "-d", "2026-07-02"]);
    add(&["30", "atm", "-a", "cash", "--to", "bnp", "-d", "2026-07-03"]);
    add(&["30", "back", "-a", "bnp", "--to", "cash", "-d", "2026-07-04"]);
    let out = ok(&mut home.plc(&["ledger", "check", "--mark"]));
    assert!(out.contains("@[[cash]] = 90.00 EUR"), "{out}");
    assert!(!out.contains("bnp"), "a zero balance is not marked: {out}");
    assert!(ok(&mut home.plc(&["ledger", "check"])).contains("1 balance assertion(s) OK"));

    add(&["1", "-a", "cash", "--assert", "-d", "2026-07-05"]);
    let before = ok(&mut home.plc(&["ledger", "reg"]));
    let err = fail(&mut home.plc(&["ledger", "check", "--mark"]));
    assert!(err.contains("expected +1.00 EUR"), "{err}");
    assert_eq!(ok(&mut home.plc(&["ledger", "reg"])), before, "nothing marked");
    ok(&mut home.plc(&["ledger", "undo"]));
    assert!(ok(&mut home.plc(&["ledger", "undo"])).contains("checkpoint"));
}
