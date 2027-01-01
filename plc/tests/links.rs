//! End to end: `plc doctor` takes the whitespace out of link targets and
//! the names of the files they reach.

mod common;

use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use common::{ok, Home};

fn spaced_vault(tag: &str) -> Home {
    let home = Home::new(tag);
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home.write("palace/notes/triage/foo bar.md", "see [[Big  Idea]]\n");
    home.write("palace/notes/triage/Big Idea.md", "idea\n");
    home.write("palace/notes/triage/scan 1.pdf", "pdf");
    home.write("palace/.obsidian/a b.json", "{}");
    let text = "[[foo bar|Foo Bar]] [[n/Big Idea#Some Part]] \
                ![[scan 1.pdf]] [[ok_name]] [[ pad ]]\n\
                [[open\n- [[x]]\n";
    home.write("palace/notes/x.md", text);
    home
}

fn read(home: &Home, rel: &str) -> String {
    fs::read_to_string(home.path(rel)).unwrap()
}

#[test]
fn doctor_reports_then_unspaces_names() {
    let home = spaced_vault("links-unspace");
    let report = ok(&mut home.plc(&["doctor"]));
    let want = "  ! 3 file(s) to rename:
      notes/triage/Big Idea.md → notes/triage/Big_Idea.md
      notes/triage/foo bar.md → notes/triage/foo_bar.md
      notes/triage/scan 1.pdf → notes/triage/scan_1.pdf
  ! 4 link(s) to rename:
      Big  Idea → Big_Idea
      Big Idea → Big_Idea
      foo bar → foo_bar
      scan 1.pdf → scan_1.pdf
  ! 5 [[link]](s) to write as @link, in 2 note(s)
  ! an alias or heading is dropped from:
      [[foo_bar|Foo Bar]] → @foo_bar
      [[n/Big_Idea#Some Part]] → @n/Big_Idea
  · left in brackets, @ can't hold them there:
      [[scan_1.pdf]]

  run `plc doctor --fix` to apply this";
    assert!(report.contains(want), "{report}");
    assert!(home.path("palace/notes/triage/foo bar.md").is_file());

    let fixed = ok(&mut home.plc(&["doctor", "--fix"]));
    assert!(fixed.contains("fixed: rewrote the files and links"), "{fixed}");
    let x = read(&home, "palace/notes/x.md");
    let want = "@foo_bar @n/Big_Idea ![[scan_1.pdf]] @ok_name @pad\n\
                [[open\n- [[x]]\n";
    assert_eq!(x, want);
    let moved = read(&home, "palace/notes/triage/foo_bar.md");
    assert_eq!(moved, "see @Big_Idea\n");
    assert!(home.path("palace/notes/triage/scan_1.pdf").is_file());
    assert!(home.path("palace/.obsidian/a b.json").is_file());

    let again = ok(&mut home.plc(&["doctor"]));
    assert!(again.contains("Links — all good"), "{again}");
}

#[test]
fn doctor_renames_nothing_over_a_taken_name() {
    let home = spaced_vault("links-taken");
    home.write("palace/notes/triage/foo_bar.md", "kept\n");
    home.write("palace/notes/a  b.md", "");
    home.write("palace/notes/a b.md", "");
    let out = ok(&mut home.plc(&["doctor", "--fix"]));
    assert!(out.contains("notes/triage/foo_bar.md already taken"), "{out}");
    assert!(out.contains("notes/a_b.md already taken"), "{out}");
    assert!(out.contains("nothing changed"), "{out}");
    assert!(home.path("palace/notes/triage/foo bar.md").is_file());
    assert_eq!(read(&home, "palace/notes/triage/foo_bar.md"), "kept\n");
    assert!(read(&home, "palace/notes/x.md").starts_with("[[foo bar|"));
}

#[test]
fn doctor_writes_links_bare_and_keeps_the_modified_time() {
    let home = Home::new("links-bare");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    home.write("palace/notes/a.md", "[[daily]]\nask @john, @a, @daily\n");
    let entry = "$ -4.50 EUR  @[[cash]] #[[tea]]\n\
                 $ -2.00 EUR  @cash\n    #milk  -2.00 EUR\n";
    home.write("palace/notes/b+ledger.md", entry);
    let path = home.path("palace/notes/a.md");
    let old = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(old).unwrap();

    let report = ok(&mut home.plc(&["doctor"]));
    let words = "though they name no note:\n      @john\n\n";
    assert!(report.contains(words), "{report}");
    ok(&mut home.plc(&["doctor", "--fix"]));
    let text = read(&home, "palace/notes/a.md");
    assert_eq!(text, "@daily\nask @john, @a, @daily\n");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), old);
    assert_eq!(read(&home, "palace/notes/b+ledger.md"), entry);
    let again = ok(&mut home.plc(&["doctor"]));
    assert!(again.contains("Links — all good"), "{again}");
}

#[test]
fn doctor_leaves_code_and_citations_as_written() {
    let home = Home::new("links-code");
    home.vault("palace");
    home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
    let texts = [
        "```sh\nif [[ -f \"$x\" && $y == 1 ]]; then\n```\n",
        "Use `[[ -z $x ]]` here. if [[ $a == b ]]; then\n",
        "```\nm = [[1 2]]\n```\n",
        "[[Smith et al]](https://x.com/p.pdf)\n",
        "- ```sh\n  if [[ foo ]]; then\n  echo [[a]]\n  ```\n",
        "1. ```toml\n   [[bin]]\n   ```\n",
        "```md\n> ```\n> [[a]]\n> ```\n```\n",
        "`name = 1\n[[bin]] and then`\n",
        "---\nup: [[a]]\n...\n",
        "\u{feff}---\nup: [[a]]\n---\n",
        "+++\n[[menu]]\n+++\n",
        "- press the ` key\n- run `echo [[bin]] now`\n",
        "# The ` key\nuse `echo [[bin]] now`\n",
        "---\ntitle: the ` key\n---\nuse `echo [[bin]] now`\n",
        "| ` | quote |\n|---|---|\n| x | `m = [[1 2]]` |\n",
        "- > ```toml\n  > [[bin]]\n  > m = [[1 2]]\n  > ```\n",
        "1. > ```toml\n   > [[bin]]\n   > ```\n",
        "a \\` then `[[a b]]` x\n",
        "```\n    ```\n[[bin]]\n```\n",
        "[see [[1]]](u)\n",
        "a\n\n---\n## S\n```toml\n[[bin]]\nm = [[1 2]]\n```\n\n---\n## M\n",
        "a\n\n---\nuse `echo [[bin]] now`\n---\n",
        "a\n\n+++\n```\n[[bin]]\n```\n+++\n",
        "---\nup: x\n---\n```\n[[bin]]\n```\n",
        "---\n- ```\n  [[bin]] [[a b]]\n  ```\n\n---\n",
        "np.array([[1, 2]]) and [[1, 2], [3, 4]]\n",
        "text\n\n    m = [[1]]\n    if [[ $a ]]; then\n",
        "<!-- [[a]] -->\n",
    ];
    for (n, text) in texts.iter().enumerate() {
        home.write(&format!("palace/notes/n{n}.md"), text);
    }
    let after = "> ```\n> x\n[[a]]\n\n- ```\n  x\n  ```\n\n[[a b]]\n";
    home.write("palace/notes/after.md", after);
    ok(&mut home.plc(&["doctor", "--fix"]));
    for (n, text) in texts.iter().enumerate() {
        assert_eq!(read(&home, &format!("palace/notes/n{n}.md")), *text);
    }
    let after = after.replace("[[a]]", "@a").replace("[[a b]]", "@a_b");
    assert_eq!(read(&home, "palace/notes/after.md"), after);
}
