//! End to end: `plc ledger stat`, the days and heatmaps of `plc stat` over
//! spending.

mod common;

use common::{ok, Home};

#[test]
fn stat_takes_the_dates_of_plc_stat() {
    let home = Home::with_vault("stat");
    for (amount, memo, account) in
        [("4.50", "coffee", "cash"), ("12", "lunch", "bank")]
    {
        let args = ["add", amount, memo, "-a", account, "-n"];
        ok(home.ledger(&args).args(["-c", "food", "-d", "2026-11-05"]));
    }
    let day = ok(&mut home.ledger(&["stat", "05", "11", "26"]));
    let head = "\n  Thu 2026-11-05   16.50 EUR spend in 2 transactions\n\n";
    assert!(day.starts_with(head), "{day}");
    let lines: Vec<&str> = day.lines().skip(3).collect();
    assert!(lines[0].starts_with("       12.00  $ "), "{day}");
    assert!(lines[1].contains("coffee"), "{day}");

    let grep = ["stat", "05", "11", "26", "-g", "coffee"];
    let one = ok(&mut home.ledger(&grep));
    assert!(one.contains("4.50 EUR spend in 1 transaction"), "{one}");

    let month = ["stat", "-", "11", "26", "-f", "tsv"];
    let tsv = ok(&mut home.ledger(&month));
    let lines: Vec<&str> = tsv.lines().collect();
    assert_eq!((lines.len(), lines[4]), (30, "2026-11-05\t16.50"));

    let none = ok(&mut home.ledger(&["stat", "06", "11", "26"]));
    assert_eq!(none, "\n  Fri 2026-11-06   no spend");
}

#[test]
fn color_is_that_of_plc_stat() {
    let home = Home::with_vault("stat-color");
    for date in [&["-"][..], &["-", "-"]] {
        for format in ["grid", "rows"] {
            let args = [&["stat"], date, &["-f", format]].concat();
            let out = ok(home.ledger(&args).arg("--color=always"));
            assert!(out.contains("\x1b[90m·"), "{args:?}: {out}");
            assert!(out.contains("\x1b[32m█"), "{args:?}: {out}");
            assert!(!ok(&mut home.ledger(&args)).contains('\x1b'));
        }
    }
}
