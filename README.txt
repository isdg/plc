PLC
===

plc is a plain-text note-taking CLI. Every subcommand does one thing: it
creates or resolves a file and prints that file's path — nothing more. It
never opens an editor, never prompts, and is never interactive. A thin zsh
wrapper takes the printed path and opens it with $EDITOR (piping list output
through fzf where a picker is wanted). This keeps the binary pure and
scriptable: the file/path side is plc's job, the editor side is the shell's.

Notes are .md files under one vault ($PALACE_DIR), each seeded with a
stamped header and linked with @links. One clock and one link graph
are shared across every note type — including ledgers.

    plc init       scaffold the vault directory tree
    plc daily      today's (or a given day's) daily note
    plc weekly     this week's (or +N/-N weeks') note
    plc shot       a timestamped snapshot note
    plc note       a named note in the notes dir (aliases: plc add, plc no)
    plc mv         rename a note, and each link to it
    plc links      where a note or a tag is linked from
    plc stat       calendar heatmap + stats of the bytes written
    plc recent     the notes changed and the shots taken last
    plc doctor     check vault health and propose repairs
    plc config     show the vault, notes dir, category or note kind paths
    plc plugin     turn plugins on and off: commands and kinds of note

plc -h lists them on one screen, and plc COMMAND -h explains each. daily,
weekly and shot are plugins that come in plc: on, until you turn one off (see
PLC PLUGIN). A kind of note of your own is a file of three lines, and then a
command beside these (see ADDING A KIND OF NOTE).

These are plugins in this repo, each installed and enabled by itself (see
PLC PLUGIN):

    plc ledger     plain-text double-entry ledger
    plc graph      draw the notes and their links like git log --graph
    plc orphans    list notes with no links in or out
    plc random     pick a note at random
    plc bar        type a shot in a bar in the terminal, or edit a note
    plc voice      leave what you say in today's note
    plc earth      the date, the Sun and daylight in a few cities


-------------------------------------------------------------------------------
THE METHOD
-------------------------------------------------------------------------------

plc's conventions aren't arbitrary. The stamp header, the @link graph,
the four note domains, and the daily → weekly → do → seasons → longs
horizons all come from PALACE, a plain-text note-taking method that predates
the binary. Its notes are text you could keep by hand; plc only removes the
typing.

The method's own documents live in docs/, kept as they were written:

    docs/README.txt        the PALACE overview, man-page style
    docs/MANIFEST          motivation, the four domains, the principles
    docs/STATE-OF-THE-ART  rules, note structure, tags, Zettelkasten
    docs/FORMAT            formatting conventions + hierarchy of plans
    docs/NAVIGATION        the hierarchy of plans
    docs/PALACE.md         the vault's core landing page
    docs/START PAGE        the vault's start page

-------------------------------------------------------------------------------
SETUP
-------------------------------------------------------------------------------

Build and install the binary, point it at a vault, say who signs your notes,
and scaffold it:

    > cargo install --path plc   # → ~/.cargo/bin/plc
    > mkdir -p ~/.plc
    > echo 'vault = ~/vault' > ~/.plc/.plcrc
    > echo 'sign = ada' >> ~/.plc/.plcrc
    > plc init
    init: ~/vault — 5 created, 0 already present (5 dirs)

plc finds the vault in $PALACE_DIR when it is set and non-empty, else in
the vault key of ~/.plc/.plcrc (a leading ~ is expanded in either), then
validates it in stages (its parent must exist, the dir must exist, and it
must contain notes/), with a pointed error at whichever stage fails.
Editors and scripts that need the absolute path can ask plc for it:

    > plc config                    # prints the resolved vault path
    > cd "$(plc config notes)"      # where plc note puts notes

~/.plc is plc's home ($PLC_HOME relocates it). It holds:

    ~/.plc/
      .plcrc                  # your defaults; plc only reads it
      <vault>/                # this machine's state for a vault, named
                              # after its root: ledger.conf, plc ledger's
                              # settings; last-transactions; and
                              # last-shot, last-weekly-shot and last-KIND,
                              # the note each used last
      .plugins/               # links to the plugins you enabled

.plcrc is "key = value" lines with # comments. plc ignores (and plc doctor
reports) any key but these:

    vault = ~/vault           # the vault, unless $PALACE_DIR is set
    sign = ada                # who signs the stamp of a note, in one word:
                              # without it plc opens notes but makes none
    notes = notes/inbox       # where plc note puts notes: under the vault
                              # when relative (default: notes/triage)
    week_start = saturday     # the day notes named by week start a week
                              # on: mon … sun, or in full (default: monday)
    <plugin>.<key> = …        # a setting of an enabled plugin

plc never writes .plcrc, so it can be a link into your dotfiles. Nothing
in ~/.plc travels with a vault, and two vaults of one name share a
<vault>/ dir.

plc doctor verifies .plcrc, that the vault resolves, and its state dir.

-------------------------------------------------------------------------------
UPGRADING TO 0.2.0
-------------------------------------------------------------------------------

From a plc before 0.2.0:

  1. Say who signs your notes, as plc did with isg: sign = NAME in .plcrc.
  2. Build plc and each plugin you use again. An older plugin says so.
  3. isg, murmur, todo and top are no longer in plc. To keep them:

         > git clone https://github.com/isdg/plc-isg ~/plc-isg
         > for k in isg murmur todo top; do
         >   plc plugin enable ~/plc-isg/kinds/$k.kind
         > done

     Your notes stay where they are, and so does the last of each. plc bar
     -m is plc bar -k murmur now.
  4. Ledgers have a dir of their own since 0.1.49: plc doctor --fix moves
     them, and plc ledger waits for that. Do it before a plc daily --fold.

-------------------------------------------------------------------------------
UPGRADING TO 0.2.18
-------------------------------------------------------------------------------

The settings of plc ledger are no longer tracked with the vault: they are
in ~/.plc/<vault>/ledger.conf. Those in <vault>/.plc/config, or in
~/.plc/<vault>/config, where 0.2.14 put them, are used until you move them:

    > plc doctor --fix

Build plc-ledger, plc-lsp and each plugin that completes links again first:
an older one still looks in the vault.

With the vault on several machines, do that on each before it pulls the
removal: one that pulls first has no settings left to move.

-------------------------------------------------------------------------------
ENVIRONMENT
-------------------------------------------------------------------------------

    PALACE_DIR    the vault root, overriding vault in .plcrc
    PLC_HOME      plc's home, holding .plcrc and machine state
                  (default: ~/.plc)
    PLC_CURRENCY  default currency for plc ledger when a line omits one
                  (default: EUR)

-------------------------------------------------------------------------------
NOTE OPTIONS
-------------------------------------------------------------------------------

The commands that create a note (daily, weekly, shot, note and those of the
kinds you enabled) take:

    -x, --postfix TEXT   append +TEXT to the created note's filename, before
                         the extension (2026-07-14T20.28.md → …+TEXT.md);
                         each run of spaces inside TEXT becomes one + too
                         (-x "a  b" → …+a+b.md), and to the stamp's
                         prefix (ada+TEXT 2026-07-14 20:28:00 +0200)
    -t, --tag TAG        seed an extra @TAG line into the new
                         note's body, under its stamp (so not with
                         shot -H)

The commands of notes named by week or number open notes too, so there both
need -n. A note there already is not rewritten: when it lacks the @TAG, plc
says so on stderr, and prints its path as ever.

daily and weekly leave a postfix as a block in the day's or week's note,
created first if need be, rather than make a …+TEXT.md. The block's stamp
is led by TEXT alone, and the note's path is printed:

    TEXT 2026-07-14 20:28:00 +0200

    @TAG                       # with -t only

Each run appends a fresh block, so plc stat dates its text; the same
block left empty at the note's end is replaced. To keep the text in a
note of its own, add -n:

    -n, --new            with -x, make …+TEXT.md

A …+TEXT.md that exists is reopened, with -n or without.

-------------------------------------------------------------------------------
THE VAULT
-------------------------------------------------------------------------------

plc init creates the canonical tree (idempotent — existing dirs are left
alone):

    <PALACE_DIR>/
      notes/
        management/
          daily/YYYY/MM/…     # plc daily, plc shot
          ledger/YYYY/MM/…    # plc ledger, once it is used
          weekly/             # plc weekly
        projects/
        sensible/
        triage/               # plc note

and the dir of each kind of note you enabled.

Every note plc creates (when the file is absent or empty) is seeded with a
header: a stamp line and a @tag link, e.g.

    ada 2026-07-19 15:22:06 +0200

    @daily

The stamp prefix is sign in .plcrc (except in numbered notes, which lead with
their own name), joined by a --postfix as the filename is: ada+review,
recipe0+review. Change sign, and plc recent shows the shots signed before with
the old one in their name. plc only creates/append; it never rewrites your
body, so you can edit freely by hand.

-------------------------------------------------------------------------------
PLC INIT
-------------------------------------------------------------------------------

Usage: plc init [DIR]

Scaffold the canonical vault directories under DIR (or the vault). Reports
how many were created vs. already present. Safe to re-run.

-------------------------------------------------------------------------------
PLC DAILY
-------------------------------------------------------------------------------

Usage: plc daily [DD [MM [YY|YYYY]] | +N | -N] [--check | --fold]
                 [-x TEXT [-n]]
       plc daily -l | --last

Create or resolve a daily note at
notes/management/daily/YYYY/MM/YYYY-MM-DD.md (tag @daily). With no
arguments it's today; a date is day, then month, then year, any left off
being today's, or +N/-N days from today, as plc stat reads it:

    --check               resolve only: print new|old<TAB><path> without
                          creating (lets the shell prompt before writing)
    --fold                fold the day's shots into its note instead;
                          with no date, every day's up to today
    -l, --list            list the notes, the latest day first, by their
                          paths in the dir plc config daily prints; a
                          shot file is none
    --last                print the last note there is, up to today's,
                          making none

A note for any day but today, past or ahead, is marked with a *.

    > plc daily                 # today
    > plc daily 1 8             # the 1st of August, this year
    > plc daily +1              # tomorrow
    > plc daily -1              # yesterday
    > plc daily -x call         # a block in today's note
    > plc daily -n -x call      # 2026-07-19+call.md, a note of its own
    > plc daily --check         # new<TAB>/…/2026-07-19.md (nothing written)
    > plc daily --fold          # every shot up to today
    > plc daily --fold -1       # yesterday's shots, into its note
    > plc daily --fold - 11     # every day of November
    > plc daily --fold 3m ..    # the last 3 months, up to today

--fold takes the shots plc shot -n left in each day's dir,
YYYY-MM-DDTHH.MM[+postfix].md, in the order they were taken, and appends
each to the daily note as a block: the shot's stamp line, a blank line,
the tags under it but @shots, then its text, blocks set off by a blank
line. A shot with no stamp gets one from its name. Each block keeps its
day in plc stat. A shot is deleted once its block reads back from the
note; one with nothing but its own stamp and @shots is just deleted. Links
to a folded shot then name the daily note, across the vault:
@2026-07-19T14.03 → @2026-07-19.

With --fold, the date can also be a month, a year or a range FROM .. TO,
as plc stat takes it: each day's shots fold into that day's note. --fold
prints the notes that took a block, one per line, or nothing at all, and
makes no note it has no block for. It folds into the plain note, so
it takes no -x. Without --fold, a daily note is one day.

A block the note holds already is not appended again, so a second --fold
changes nothing. A shot written again after its fold, from an editor that
still had it open, comes back and is folded again, as a second block.
Shots elsewhere (plc shot -p) are left alone; a daily note that linked its
own shots now links itself.

-------------------------------------------------------------------------------
PLC WEEKLY
-------------------------------------------------------------------------------

Usage: plc weekly [+N | -N] [--fold | -x TEXT [-n]]
       plc weekly -l | --last

Create or resolve this week's note, or the one N weeks after or before, at
notes/management/weekly/<GGGG-Www>.md (e.g. 2026-W29.md, tag @weekly).
A week starts on week_start (.plcrc, default Monday) and takes the ISO
week number of its Thursday, the ISO week holding most of its days: from
Monday it is the ISO week, and from Saturday, Saturday and Sunday join the
next ISO week. A note for any week but this one is marked with a *.

    --fold    fold the shots written beside the weekly notes instead,
              each into the note of its week, and print the notes that
              took one; with no offset, every week's up to this one, with
              +N/-N, that week's; no -x, as for plc daily --fold
    -l, --list, --last
              list the notes, the latest week first, or print the last one
              there is, up to this week's, as plc daily does

A weekly shot file is a plc shot -w -n; the blocks, the
deleted shots and the rewritten links are as for plc daily --fold, with
@GGGG-Www in place of the day:

    > plc shot -w -n -i "plan the trip"
    > plc weekly --fold         # every weekly shot into its week's note
    > plc weekly --fold -1      # last week's only

-------------------------------------------------------------------------------
PLC SHOT
-------------------------------------------------------------------------------

Usage: plc shot [-w] [-n] [-i TEXT] [-H] | -p PATH [-i TEXT] [-H]
       plc shot [-w | -p PATH] --last [--line]
       plc shot [-w] -l

Take a timestamped snapshot: a block in today's daily note, or in this
week's with -w. The note's path is printed:

    ada 2026-07-14 20:28:00 +0200    # TEXT <now> with -x TEXT

    @TAG                             # with -t only
    the text                         # with -i only

With no such note yet, the shot just creates it, as plc daily does: its
header is stamped now, so the text goes right under it, and only -x adds
a block of its own.

    -w, --weekly       go to this week's note rather than today's
    -n, --new          make a file, YYYY-MM-DDTHH.MM.md (tag @shots),
                       beside the note instead
    -p, --path PATH    make the file in PATH (created if absent). A leading
                       @ resolves against the vault root (@notes/inbox);
                       otherwise PATH is relative to the cwd (or absolute)
    -i, --inline TEXT  write TEXT under the stamp (in a file, in place of
                       the @shots tag)
    -H, --no-header    make a file with no stamp header (with -i, just the
                       text; alone, an empty note)
    -l, --list         write nothing: list the shots, the last first, or
                       with -w the weekly ones, as plc recent -k ds does
    --last             write nothing: print the note the last shot went to,
                       with -w the last weekly one, or with -p the last
                       file in PATH, by its name
    --line             with --last, print <line><TAB><path>: the line the
                       shot starts on, found by its stamp

A file is named by the minute, so a second one taken with -i within it goes
into the same file, as a block of its own, or with -H after a blank line.

    > plc shot -i "call back"     # into today's note
    > plc shot -w -i "plan trip"  # into this week's
    > plc shot -n                 # a file of its own

The last note is recorded in ~/.plc/<vault>/last-shot, a weekly one in
last-weekly-shot too; when it is gone, --last is the newest shot file. One
taken with -p is not recorded.

plc daily --fold moves a day's shot files into its daily note, and plc
weekly --fold those beside the weekly notes into their week's.

-------------------------------------------------------------------------------
PLC NOTE
-------------------------------------------------------------------------------

Usage: plc note NAME | -n NAME | -l | --last

plc add and plc no are the same command.

Create or resolve NAME.md (.md appended if missing) in the notes dir, the
one plc config notes prints: notes in .plcrc, under the vault unless
absolute, else <vault>/notes/triage. A new note holds the stamp line, a
@triage line (and a @TAG line with -t), a blank line, and NAME
as typed, less .md and any --postfix. Each run of spaces in NAME becomes
one _ in the file name, as plc doctor has it: foo bar makes foo_bar.md. A
note there already as foo bar.md is still opened. A note of that name
anywhere in the vault, outside hidden dirs and matched as links match
names, is kept and its path printed instead; one name two notes share is
refused. NAME is one file name: a / in it is refused, unless it is the path
in the notes dir of a note there already, as -l lists it. Unless notes is
absolute, the vault must validate.

    > plc note idea             # <vault>/notes/triage/idea.md
    > plc no idea -t review     # the same, with a @review line too

    -l, --list        list the notes in the notes dir, newest first, by
                      their paths in it
    --last            print the one of them changed last, making none

-------------------------------------------------------------------------------
PLC MV
-------------------------------------------------------------------------------

Usage: plc mv [-n] NOTE NAME

Rename a note to NAME.md in the dir it is in, and each link to it in the
vault: @idea, [[idea|alias]] and [[idea#Heading]] get the new name and keep
the rest. NOTE is a name, as links match names, or a path: from here, the
vault or its notes/. Spaces in NAME become _, as in plc note, and the title
plc note seeded follows while it is still the old name. The new path is
printed, and on stderr how many links changed:

    > plc mv -n idea "a plan"    # only say what would change
    notes/triage/idea.md → notes/triage/a_plan.md
         2  notes/management/daily/2026/12/2026-12-23.md
    > plc mv idea "a plan"
    2 link(s) in 1 note(s)
    /home/ada/vault/notes/triage/a_plan.md

    -n, --dry-run    change nothing, list the notes that would change

  - Every note is written or none: if one can't be, or changed meanwhile,
    those before it are put back. Each keeps its modified time.
  - The accounts, categories and tags of ledger entries stay, even one
    named like the note: plc ledger account -r renames those. So do links
    in code, in HTML or right before a [ or (. Each place left is listed by
    line, and each note that isn't UTF-8, whose links are not read.
  - An editor with a changed note open may not notice, as its time is kept:
    reload it (:e) before you write, or rename from the editor by plc-lsp.
  - Links that say NAME already will lead to the note, and are counted.
  - Refused: a NAME another note has, a note whose name two notes share,
    and a note plc named itself (a day, a week, a number), as plc finds it
    by that name.

-------------------------------------------------------------------------------
PLC LINKS
-------------------------------------------------------------------------------

Usage: plc links NAME [-f list|tsv]

List each passage that links to a note or a tag, the last written first,
with when, the type and name of the note it is in, as in plc recent:

    > plc links idea
    2026-12-23 11:42  dl  2026-12-23
        Ada likes @idea, and wants
        it by May

    2026-12-01        --  projects/garden
        - ask about @idea

A passage is a paragraph, or an item of a list. A tag alone under a stamp
shows the text it stands over, so plc links review reads what you tagged
@review. A passage is dated by the stamp above it, else by the day in the
file's name, else by when the file changed. A note nothing links to prints
nothing; a name that is no note and no link is an error.

    -f, --format     list (default), or tsv: the columns of plc recent -f
                     tsv, the passage on one line, for scripts

-------------------------------------------------------------------------------
PLC ORPHANS
-------------------------------------------------------------------------------

Usage: plc orphans [-r DIR] [-v] [-m]

A plugin, in this repo:

    > cargo install --path plc-orphans && plc plugin enable orphans

List orphan notes — those with neither outbound nor inbound links.
Accounts, categories, and tags used by plc ledger are links too, so they
take part in this graph.

    -r, --root DIR   search root (default: <PALACE_DIR>/notes)
    -v, --verbose    show mtime + size beside each path
    -m, --mentions   list instead the notes no link leads to, though others
                     say their name, and the first 5 places that do:
                     reading_list as "reading list" or "Reading-list" too.
                     Code, web addresses and stamps don't count, nor do
                     names under 8 letters, or 6 in several words: they are
                     said too often to mean the note

A tag is a link out, so a note plc seeded with one is no orphan, but -m
lists it while nothing links to it.

-------------------------------------------------------------------------------
PLC RANDOM
-------------------------------------------------------------------------------

Usage: plc random [-k KIND]

A plugin, in this repo:

    > cargo install --path plc-random && plc plugin enable random

Pick a note at random and print its path: any note of the vault, each as
likely as any other, a shot with a file of its own too. Those a program
makes, such as ledgers, are left out.

    -k, --kind KIND  only a note of this kind: note, daily, weekly or one
                     you enabled, a program's too

To read it in your editor, or change its text in a bar in the terminal:

    > ${EDITOR:-vim} "$(plc random)"
    > plc bar -e "$(plc random)"

-------------------------------------------------------------------------------
PLC STAT
-------------------------------------------------------------------------------

Usage: plc stat [DATE | FROM .. TO] [-f FORMAT]
                [--color auto|always|never]

The bytes written each day. The date is read as plc daily reads it, a
field left off being today's, or +N/-N days from today; - for a whole
field widens it to a month or a year. A day lists the notes written on
it; a month or a year is drawn as a heatmap:

    plc stat                today
    plc stat 27             the 27th of this month
    plc stat 27 09 25       27 Sep 2025
    plc stat -1             yesterday
    plc stat -              this month
    plc stat - 09 25        September 2025
    plc stat - -            this year
    plc stat - - 25         2025

A range, FROM .. TO, shows every day between, both ends included. Each end
is a date as above, standing for its first day on the left and its last on
the right, or an amount back from today: 3m, 2w or 30d, a + counting
ahead, -N days as for a date. Left off, the start is January 1 of the
end's year and the end is today. A range that is one day, month or year is
shown as one.

    plc stat 3m ..          the last 3 months, up to today
    plc stat 2w ..          the last 2 weeks
    plc stat - 09 .. - 11   September to November
    plc stat - 11 25 .. - 02
                            November 2025 to February
    plc stat 15 08 ..       15 August to today
    plc stat .. - 03        January to March

-3m does not work: plc's argument parser reads it as flags, so an amount
back carries no sign.

Every note in the vault counts but those in hidden directories and those a
program makes, such as ledgers, whose transactions plc ledger stat counts.
A note's text
belongs to the stamp above it, "<signature> YYYY-MM-DD HH:MM:SS +ZZZZ":
the header plc seeds, or one written inline, so a note kept for weeks
counts on each day it grew. Stamps, the signature that starts a stamp
line, and the seeded header, the name of one you named yourself included,
count for nothing, so a note only opened is an empty day; so do the lone
@tag lines under a line that is only a stamp, wherever it stands. Text
above every stamp is dated by the note's file name, else its mtime.

The levels end at the quartiles of the year's written days, as GitHub
scales contributions, or a range's own, and the legend shows them. Each day is a shade
glyph (· ░ ▒ ▓ █); on a terminal, empty days are bright black and the
rest green, the terminal's own ANSI colours, so the heatmap follows its
light and dark themes. Piped, or with NO_COLOR set, the glyphs are
plain. plc ledger stat takes --color too.

-f picks how it is shown; a format that does not fit the date is an
error:

    grid    a month, year or range (default): a row per weekday and a
            column per week, as GitHub draws it; a month heads each
            week's column with its first day, so the Tuesday under 8 is
            the 10th
    rows    a month, year or range as a row of days per month, with the
            days written and total; a month gets a day axis
    plot    a month, year or range as an ASCII line chart, a range of
            over 93 days in 7-day bins
    list    a day (default): its notes, most bytes first
    tsv     YYYY-MM-DD<TAB>bytes for each day of a month, year or range, or
            path<TAB>bytes for each note of a day, for scripts

    --color WHEN          colour the glyphs: auto (on a terminal, the
                          default), always, or never

-------------------------------------------------------------------------------
PLC RECENT
-------------------------------------------------------------------------------

Usage: plc recent [-n N] [-f list|tsv] [-k TYPE] [-x TEXT] [-t TAG]

The notes changed and the shots taken last, newest first, each with when,
its type and its name; a shot's first line of text follows:

    > plc recent -n 5
    2026-12-23 15:10  dl  2026-12-23
    2026-12-23 11:42  ds  2026-12-23T11.42  call back
    2026-12-23 10:20  nt  on-reading
    2026-12-22 17:05  ws  2026-12-22T17.05  trip
    2026-12-21 20:15  --  projects/plc

The type says where the note is:

    dl    a daily note            wk    a weekly note
    ds    a shot                  ws    a weekly shot
    nt    a note where plc note   --    any other, by its path
          puts them

and a kind of note you enabled, or that an enabled plugin makes, has its own:
lr, say, for those of plc ledger.

A note is dated by its mtime, so an edit in any editor counts, but so does
a git pull that writes it. A shot in a daily or weekly note is dated by its
stamp: any line below the note's header that is only a stamp is one, a -x
block of plc daily too. A shot that began its note is the note's header, and
shows as the note. When a note last changed within a minute of a shot in it,
only the shot is listed, unless -x or -t leaves that shot out.

    -n, --number N   how many to show (default: 10)
    -f, --format     list (default), cut to the terminal's width, or tsv:
                     time, type, name, path, the line it starts on and a
                     shot's text, empty for a note, for scripts
    -k, --kind       only those of this type, or of several: -k ds,ws
    -x, --postfix    only those plc daily -x TEXT, plc shot -x TEXT and the
                     like made: +TEXT in a note's file name or a shot's
                     stamp; -x "a b" asks for both, in any order
    -t, --tag        only those with a @TAG line under their stamp, or
                     at the top of a note with none

-k, -x and -t filter before -n counts, and match whole names, in any case. With
several, an entry has to fit them all. A shot and the note it is in are matched
apart, each by its own postfix and tags:

    > plc recent -x work -n 5   # the last 5 with +work
    > plc recent -t daily       # daily notes, without their shots

-------------------------------------------------------------------------------
PLC LEDGER
-------------------------------------------------------------------------------

A plugin, in this repo; its second name is yours to choose, or leave out:

    > cargo install --path plc-ledger && plc plugin enable ledger
    > plc plugin enable ledger --as lr      # plc lr is plc ledger

Plain-text, double-entry ledgers kept in the same vault — one +ledger.md
file per day, in notes/management/ledger by YYYY/MM. Those of a plc before
0.1.49 are among the daily notes: plc doctor --fix moves them, and plc ledger
waits until it has. Do that before a plc daily --fold, which would take one
named as a shot is, 2026-07-19T14.03+ledger.md, for a shot. Quick tour:

    > plc ledger add 4.50 Blue Bottle -a cash -c coffee    # an expense
    > plc ledger add 2400 pay -a bnp -c salary --income    # income
    > plc ledger add 200 ATM -a bnp --to cash              # a transfer

    > plc ledger report       # net, by account/category
    > plc ledger bal          # net-worth snapshot
    > plc ledger reg -g coffee # register, filtered

ledger has its own subcommands (add, edit, rm, report, reg, balance/bal,
check, fmt, stat, account/acc, last, undo) and a full grammar for dates,
transfers, splits, tags, balance assertions, hierarchy, and inline
arithmetic in the amount. You can declare a vocabulary of accounts
(--physical) and categories (--ephemeral) with plc ledger account -a NAME
that add validates against — and rename one across every ledger with
plc ledger account -r OLD NEW (ids preserved) — and reverse a mistake with
plc ledger undo. Settings live in ~/.plc/<vault>/ledger.conf.

Every added transaction carries a stable ^-prefixed short hash (git-commit
style); plc ledger edit <id> targets one by that hash (a unique prefix, like
git) to change a field in place or print its path:line for your editor —
the frozen id survives the edit.

See docs/ledger.md for the complete ledger manual.

-------------------------------------------------------------------------------
PLC DOCTOR
-------------------------------------------------------------------------------

Usage: plc doctor [--fix]

Check the vault's health and propose repairs. It runs even without a
resolved vault, so it can diagnose the config itself: keys in .plcrc it
ignores, whether the vault resolves to a real one, and its machine state
dir. It then checks the links.

A link is @name: an @ at the start of a line or after a space, an opening
bracket or quote, * or |, up to the next space or bracket, less the
punctuation closing a sentence. So me@mail.com is none, nor is an @ in
code. [[name]] reads the same, and is what plc writes for a name @ can't
hold. doctor lists the [[links]] to write as @name, and --fix rewrites
them:

    [[note]]                → @note
    [[note#Heading]]        → @note#Heading
    [[note#Two words]]      → @note      the heading is lost
    [[note|my alias]]       → @note      so is the alias
    ![[scan.pdf]], [[#Top]]   stay, as does any link @ can't hold

It names each link that loses something first, and each @word in prose that
now reads as a link. A note keeps its modified time. --fix has no undo:
commit the vault before it.

It lists whitespace in names too: link targets like [[foo bar]] and
the files outside hidden dirs named like foo bar.md, each run of whitespace
to become one _ (not +, which joins a --postfix); a link's path, |alias,
#heading and ^block stay as written. --fix renames them, unless a new name
is taken.

Last come the checks of each enabled plugin. plc ledger first looks for
settings in an old place, which --fix moves to ~/.plc/<vault>/ledger.conf,
unless others are there. It then audits them — accounts/categories used but
not declared (or vice versa), a name declared as both @ and #, a missing
default currency, transactions missing a stable ^id — printing a fix command
for each; --fix imports the names, sets the currency and backfills the ids.
Ledgers still among the daily notes come first: the --fix that moves them
repairs nothing else of the ledger's, but lists it for the next.

    > plc doctor
    > plc doctor --fix

-------------------------------------------------------------------------------
PLC CONFIG
-------------------------------------------------------------------------------

Usage: plc config [vault|notes|cats|daily|weekly|KIND]

Print resolved locations with a leading ~ expanded, without validating
the vault:

    vault    (default) $PALACE_DIR, else vault in .plcrc. It fails, saying
             how to set one, when neither is.
    notes    the dir plc note writes to: notes in .plcrc, under the vault
             unless absolute, else <vault>/notes/triage
    cats     the categories, one per line: every dir in <vault>/notes but
             hidden ones, sorted. mkdir one there to add a category.
    daily    the dir these notes live in, under <vault>/notes:
    weekly   management/daily (by YYYY/MM; shots go there too) and
             management/weekly
    KIND     the same for a kind of note you enabled. A picker over plc
             KIND -l previews its names from there.

    > plc config
    > cd "$(plc config notes)"
    > cd "$(plc config cats | fzf)"

-------------------------------------------------------------------------------
PLC PLUGIN
-------------------------------------------------------------------------------

Usage: plc plugin [enable NAME|PATH [--as NAME] | disable NAME]

A plugin is a program or, as in ADDING A KIND OF NOTE, a NAME.kind file. This
is about the first.

A plugin adds a command: plc NAME runs its binary, plc-NAME, with the rest
of the arguments, as if it were built in. It is off until you enable it,
once per machine, so a binary that happens to be named plc-something never
adds a command by itself:

    > plc plugin enable voice             # plc-voice on PATH
    > plc plugin enable ./bin/plc-voice   # or one elsewhere
    > plc plugin enable voice --as v      # plc v runs it too
    > plc plugin disable voice            # its binary stays
    > plc plugin
      daily   enabled    built in
      weekly  enabled    built in
      shot    available  built in
      voice   enabled    ~/.cargo/bin/plc-voice
      mail    available  ~/.cargo/bin/plc-mail

For a script or an editor that wants a command of its own for each kind of
note, plc plugin -f tsv has a row of five columns for each plugin: its name and
state, what it is, the type of its notes in plc recent and where they are. What
it is says what the command takes: given, week, index, one, own or dated, as
names in ADDING A KIND OF NOTE, or program.

daily, weekly and shot are in plc itself, and on until you disable them. One
that is off has no command, and with daily or weekly go its type in plc
recent, its key in plc config and its dir in plc init. Its notes stay, as any
others. What would write to them stops instead: with daily off, plc shot, plc
bar and plc voice go to the weekly note with -w, and the last two to one by
name too. plc ledger has notes of its own, and does without.

  - An enabled plugin is a link in ~/.plc/.plugins to the path it was found
    at, so installing it again there needs no second enable.
  - The commands of plc itself always win: a plugin can't take their names.
  - One whose binary is gone is listed as broken; plc doctor reports it, and
    settings in .plcrc that no enabled plugin reads.
  - plc doctor asks each enabled plugin for checks of its own, and with
    --fix for their safe repairs.

-------------------------------------------------------------------------------
PLC BAR
-------------------------------------------------------------------------------

Usage: plc bar [-w | -n [NAME]] [-x TEXT] [-t TAG]
       plc bar -k KIND [NAME] | -e [NAME|PATH]

A plugin, in this repo: it takes a shot typed in place in the terminal, with
no editor, and prints the path of its note:

    > plc bar
    ────────────────────────────────────────────────────────────────────
    > call Anna about the lease
    ────────────────────────────────────────────────────────────────────
      daily                 enter save   shift-enter line   esc cancel

    -w, --weekly        go to this week's note rather than today's
    -n, --note [NAME]   go to the note NAME, asked for when not given, found
                        or made as plc note does
    -k, --kind KIND     go to the note NAME of this kind, one you name
                        yourself, asked for when not given; change its text
                        when plc KIND finds one
    -e, --edit [NAME|PATH]
                        change the text of the note NAME, asked for when not
                        given, or of the one at PATH; it makes none
    -x, --postfix TEXT  sign it TEXT, as plc shot does
    -t, --tag TAG       put a @TAG line above the text

The NAME of -n can come after the other flags: plc bar -n -x call idea.

To set it up:

    > cargo install --path plc-bar && plc plugin enable bar

and in .plcrc, if you like, how the bar looks, in plc voice too:

    bar.style = fx            # or claude, the one above, by default

    plc v0.1.0

    ┃ call Anna about the lease

    daily   enter save   shift-enter line   esc cancel

  - The text wraps at 66 columns, or sooner in a narrower terminal. Its
    note gets lines of 66 at most too, broken as prettier does with
    proseWrap: always, but your own short lines are not joined. Code,
    tables, headings, links and ledger entries stay whole. A note you
    change has all its long lines broken.
  - Tab switches between today's note and this week's, and the status line
    says which, then the postfix and the @TAG; with -n, -m or -e it does
    nothing.
  - Right after a link being typed, Tab completes it instead, with what
    plc-lsp would: a note after @ or [[, an account or a category too, and
    on a ledger entry after # and ~. The only name goes in at once; of more,
    those that start with what is typed come first:

        > call Anna about @lea
        ────────────────────────────────────────────────────────────────
          lease_paris     notes/home/lease_paris.md
        ▌ lease_renewal   notes/home/lease_renewal.md
          2/2                  enter accept   tab next   esc close

    Typing on narrows them. Tab, Ctrl-J or Ctrl-N goes down and Shift-Tab,
    Ctrl-K or Ctrl-P up; Enter or Ctrl-Y puts the name in, and Esc or Ctrl-E
    closes the list. To switch notes right after a link, type a space first.
  - Alt-X, Alt-T, Alt-N and Alt-W turn the flag of that letter on or off
    while you type. The first three ask for what the flag takes in the
    status line, under the text, and begin with what it had last. Enter sets
    it, or leaves it off when blank, and Esc goes back:

        postfix: call                               enter set   esc back

    A shot goes to one note, so the last key wins: Alt-W leaves a named one
    for this week's, and Alt-N off goes back to where the shot was going.
    With -m or -e they do nothing.
  - With -n, the status line says whether the note is new or there already,
    and Enter creates it or appends to it. The line below says where one
    there is, how long, and when it changed; so it does with -e, and while
    you type the name -n, -m or -e asks for:

        idea   append   enter append   shift-enter line   esc cancel
        notes/work/idea.md   42 lines   changed 3 days ago

  - Shift-Enter starts a new line; Alt-Enter and Ctrl-J do too, in a
    terminal that can't tell Shift-Enter from Enter. In tmux it takes:

        set -s extended-keys on
        set -s extended-keys-format csi-u

  - A pasted text keeps its lines, and is not saved until Enter.
  - Esc leaves without saving, asked twice when there is text. Ctrl-C clears
    the text, and leaves when there is none.
  - Ctrl-R searches the text up and Ctrl-S down, as you type, and again
    for the next match, around its ends. Enter stays there, Esc goes back.
  - Alt-J jumps in the text in view, as flash.nvim does: type what is there,
    a letter or more, then the label that shows after it. Enter goes to the
    nearest, Esc goes back. A label is found by its key, on a Russian layout
    too, and is never a letter that may be the next one typed.
  - Ctrl-I goes back to where a jump left from, and Ctrl-O forward again: a
    search, Alt-J, Alt-R, Alt-<, Alt->, Alt-{ or Alt-}. In a terminal that
    can't tell Ctrl-I from Tab it is Tab; tmux can with the two settings
    above.
  - Ctrl-Shift-S puts the text aside, and brings it back when there is none, in
    this bar or a later one; with a text in both, they change places. The
    status line says when one waits. It is kept in ~/.plc/<vault>/bar, as
    plain text, and goes to the note of the bar it is saved from. Alt-S
    does too, in a terminal that can't tell Ctrl-Shift-S from Ctrl-S; tmux
    can with the two settings above.
  - A note there already is shown without its stamp and the tags on top,
    which are kept. Enter saves its text, and does nothing while there is
    none; Esc asks twice only after a change, and Ctrl-Shift-S is off. A
    word after -e is a name, unless it is a .md file in the current
    directory; with a / it is a path. To change a note, or the last of a
    kind:

        > plc bar -e idea
        > plc bar -e "$(plc recipe)"

  - A note that changed on disk since is not saved over: Enter says so, and
    leaving prints your text. One with control characters is refused.
  - Ctrl-_ undoes, a cleared text too, and Ctrl-Y puts back what Ctrl-C,
    Ctrl-W, Ctrl-U or Ctrl-K deleted.
  - The crate is a library too: plc voice draws its bar with it.

-------------------------------------------------------------------------------
PLC VOICE
-------------------------------------------------------------------------------

Usage: plc voice [NAME | [-w] [-n]] [-f FILE | -i] [-x TEXT] [-t TAG]

A plugin, in this repo: it leaves what you say in today's note, or the note
NAME, and prints the note's path. The text is a block as plc shot makes one,
signed voice rather than by you, so what you said can be told from what you
typed:

    > plc voice -x call
    ────────────────────────────────────────────────────────────────────
    > позвонить Анне насчёт договора
    ────────────────────────────────────────────────────────────────────
      ● 0:04  ▂▅▇▃▁▂▆▄   daily   voice+call   enter save   esc cancel

    voice+call 2026-12-22 14:03:05 +0100

    Позвонить Анне насчёт договора.

The text in the bar is a guess at what you have said so far, its last words
dim while they may still change. Enter transcribes the whole recording
again, and only that goes in the note. Esc leaves no note.

It records from the microphone (macOS), or takes the text on stdin when that
is piped, from a transcriber say.

    NAME                go to the note NAME, found or made as plc note does
    -w, --weekly        go to this week's note rather than today's
    -n, --new           make a file of its own beside the note, as plc shot
                        -n does: YYYY-MM-DDTHH.MM+voice.md, stamped ada+voice
    -f, --file FILE     transcribe a recording, which stays as it is
    -i, --inbox         transcribe every recording in voice.inbox
    -x, --postfix TEXT  add +TEXT to the signature
    -t, --tag TAG       put a @TAG line above the text

What you record away from this machine, on a phone say, comes in with -i.
Have it sync to a folder here, and name that in .plcrc:

    voice.inbox = ~/voice

    > plc voice -i              # each into the note of its day
    > plc voice -i idea         # all into the note idea

Each is stamped with the time it was made and goes into the note of that
day, or with -w of that week, at its end. Then it moves to done in the
folder. The notes are printed, one a line. A recording that fails, or has no
speech, stays where it is, and the rest go on.

The time a recording was made is what it says itself, else what its name
does (2026-12-21 21.40.m4a, REC20261221214005.wav), else when the file last
changed, which a sync may have touched. With a date alone in its name it is
stamped 00:00:00, unless the file changed that day.

It listens on this machine alone, with a model for Russian and English.
Building it takes CMake and a C++ compiler, so it is built only when asked
for: cargo build and cargo test leave it out, --workspace brings it in, and
in the flake it is a package of its own, plc-voice. To set it up:

    > cargo install --path plc-voice && plc plugin enable voice
    > brew install ffmpeg
    > curl -L --fail --create-dirs \
        -o ~/.local/share/plc/gigaam-v4-e2e-rnnt-Q8_0.gguf \
        https://huggingface.co/handy-computer/gigaam-v4-e2e-rnnt-gguf/resolve/main/gigaam-v4-e2e-rnnt-Q8_0.gguf

and in .plcrc:

    voice.model = ~/.local/share/plc/gigaam-v4-e2e-rnnt-Q8_0.gguf
    voice.input = :0          # the microphone, as ffmpeg numbers them

  - The model is GigaAM v4, 255 MB. Any speech model transcribe.cpp runs
    will do: https://github.com/handy-computer/transcribe.cpp
  - A recording is deleted once its note is written. If anything fails, or
    you press Esc or Ctrl-C, it stays in ~/.plc/<vault>/voice.
  - Its lines are 66 columns at most, as those of plc bar.
  - With no speech, or no text, it fails and writes nothing.
  - A NAME that is a file here, as memo.m4a or ./memo, is refused: a
    recording goes after -f. One with no extension, or .md, is a note's.
  - plc daily --fold moves the files -n made into their day's note, and plc
    weekly --fold those of -w -n into their week's.

-------------------------------------------------------------------------------
PLC EARTH
-------------------------------------------------------------------------------

Usage: plc earth [DATE] [--bar height|shades]
       plc earth sun [CITY] [DATE]
       plc earth year [CITY] [DATE]
       plc earth map [DATE] [--style braille|blocks]

A plugin, in this repo:

    > cargo install --path plc-earth && plc plugin enable earth

It shows the date, how far the Earth is from the Sun, and day and night in a
few cities. All of it is worked out from the date and the cities'
coordinates: it reads no vault and no network, and writes nothing.

    > plc earth
      Thursday 24 December 2026   day 358 of 365   week 52
      Earth  147.14 M km from the Sun, 30.28 km/s, declination -23.41°

      city        time   0h    6h    12h   18h       day   change   height
      Paris       16:24  ·········▂▄▅▆▆▅▃┃·······   8h15     +12s    +3.4°
      New York    10:24  ·······▁▄▆┃██▇▆▃▁·······   9h16     +10s   +22.5°
      Moscow      18:24  ·········▁▃▄▄▄▃▁··┃·····   7h01     +17s   -18.5°
      ...

    sun     the Sun's height through a day, with its rise, noon and set, and
            the three twilights
    year    a row for the 21st of each month: daylight on the clock, how
            long the day is, and the year's longest and shortest day
    map     the world, land by day apart from land by night

  - The date is read as plc daily reads it; plc earth year takes a whole
    month or year too. On another date, the time of day is the present one.
  - A bar has a cell an hour, and ┃ at the present one. The heights in it
    are next to the highest Sun on the board, so cities compare.
  - change is how much longer the day is than the one before, and height how
    high the Sun is now, below the horizon when negative.
  - Times are good to about a minute, less so near the poles.

It knows Paris, London, Amsterdam, New York, Moscow, Saransk and Chamzinka.
The rest is in .plcrc:

    earth.city.curr = paris       # where you are, by default Paris
    earth.city.home = 48.11, -1.68, Europe/Paris
    earth.city.NAME = LAT, LON, ZONE
    earth.cities = paris, new york, home   # those to show, by default all
    earth.bar = shades            # or height, by default
    earth.map = blocks            # or braille, by default

An empty home is left out.

-------------------------------------------------------------------------------
ADDING A KIND OF NOTE
-------------------------------------------------------------------------------

A kind of note is a file, NAME.kind, written as .plcrc is. One for recipes,
recipe.kind:

    names = index
    dir = notes/cooking
    code = re
    tag = food

dir is where its notes are, under the vault; code their type in plc recent,
two letters or digits; tag the @tag of a new one, by default the name.

It is a plugin, off until you enable it, and can be in any repo:

    > plc plugin enable ./recipe.kind
    Enabled recipe: ~/kinds/recipe.kind

That makes plc recipe, plc config recipe and plc recent -k re, each with its
help, and has plc init create the dir. names says how its notes are named,
and with that what plc recipe does:

    given    you name each: plc recipe soup creates or resolves soup.md, as
             plc note does, a note of that name elsewhere in the vault too
    week     one a week: plc recipe -n makes recipe-2026-W53.md
    index    numbered: plc recipe -n makes recipe0.md, recipe1.md, … and
             -n -f 1 a follow-up of the second, recipe1a.md
    one      there is one, at file = notes/recipes.md in place of dir, which
             plc recipe creates or resolves
    own      another program makes them: there is no command, and plc stat
             leaves out what they say

Each but the last two lists its notes, newest first, with -l, and prints the
last with --last. By week or number, plc recipe alone prints the last one too:
the one made or opened last, which ~/.plc/<vault>/last-recipe records on this
machine, or failing that the one of the latest week, or changed last. -l marks
it with a *, and -L NAME makes another the last without opening it. A note
moved to a dir in there is listed by its path, and keeps its week or number.

github.com/isdg/plc-isg has four such files to start from, one for each way
but the last.

  - Two kinds share no name, code or dir, nor is the dir of one in that of
    another: plc plugin enable says what is in the way.
  - The link leads to your file, so a change to it counts at once. One that
    breaks it takes away that command alone, and one that makes two kinds
    clash takes away neither: plc doctor says what is wrong.
  - plc plugin disable recipe leaves the file and the notes, which plc recent
    then shows by their path.

What needs a command of its own is a program instead, as below. It can have
a kind of note too.

-------------------------------------------------------------------------------
WRITING A PLUGIN
-------------------------------------------------------------------------------

A plugin is a Rust binary named plc-NAME, in this repo or in its own, over
the plc-plugin crate:

    [dependencies]
    plc-plugin = { git = "https://github.com/isdg/plc" }

It takes shots through the context it is given, which find the vault, stamp
and record them as plc shot does:

```rust
fn main() -> std::process::ExitCode {
    plc_plugin::run("jot", |ctx| {
        let shot = plc_plugin::Shot::daily().text("hello").postfix("jot");
        Ok(ctx.shot(&shot)?.display().to_string())
    })
}
```

What it returns is printed on stdout, an error on stderr with exit code 1.
plc_plugin::wrap::text breaks long lines as the notes have them.
ctx.open gives it the text of a note to change, and saves it if the note is
still as it was; ctx.notes lists them. ctx also gives it the vault's root,
its own settings (jot.KEY in .plcrc) and a dir for its state on this machine,
~/.plc/<vault>/jot.
plc-plugin/examples/plc-jot.rs is a whole plugin.

The arguments, the terminal and stdin are the plugin's own. plc adds only
PLC_PLUGIN_API, the version of what they share: a plugin built for another
version writes nothing and asks to be rebuilt.

A plugin with something to check in the vault gives plc doctor a section to
print, and repairs it when fix is set:

```rust
plc_plugin::Plugin::new("jot")
    .doctor(|ctx, fix| Ok(String::new()))
    .run(|ctx| Ok(String::new()))
```

plc then runs it with PLC_PLUGIN_API ending in +doctor, and --fix as its
only argument, if any.

A plugin that makes notes of its own says where, and the type plc recent is
to show them as:

```rust
plc_plugin::Plugin::new("ledger")
    .kind("notes/management/ledger", "lr")
    .run(|ctx| Ok(String::new()))
```

plc asks for it when the plugin is enabled, and again when its binary has
changed, by running it with no argument and PLC_PLUGIN_API ending in +kind;
plc doctor asks each plugin anew. An answer that takes over 5 seconds is none.
It is kept in ~/.plc/.plugins/.kept, so the notes are still known once the
plugin is disabled; a second plc plugin disable has plc forget them. On a
machine where the plugin was never enabled, or not since 0.1.50, they are
notes like any other.

A program that does not name PLC_PLUGIN_API can't answer, and is not run.

-------------------------------------------------------------------------------
HOW IT RUNS DAY TO DAY
-------------------------------------------------------------------------------

plc prints a path; your shell does the rest. The intended pattern (zsh):

    daily()  { ${EDITOR:-vim} "$(plc daily "$@")" }
    note()   { local pick; pick=$(plc note -l | fzf) &&
        ${EDITOR:-vim} "$(plc note "$pick")" }

For an interactive login you might need to run (e.g.) a decrypt/mount step
for the vault yourself before plc can see notes/ — plc will tell you which
validation stage failed if the vault isn't ready.

-------------------------------------------------------------------------------
PLC GRAPH
-------------------------------------------------------------------------------

A plugin, in this repo:

    > cargo install --path plc-graph && plc plugin enable graph

plc graph draws the vault the way git log --graph draws history. Every
note is a row, newest first by its stamp (else a date in its file name,
else its mtime); a link to an older note is a parent edge, so a note
linking several older notes is a merge. Notes with no parent are drawn o
rather than *, so a root above an unrelated note never reads as linked.

    > plc graph | less -S
    *   2026-01-05  d2
    |\
    | | o 2026-01-04  lone (tag)
    | * 2026-01-03  d1 (revolut)
    |/
    | o 2026-01-02  later
    o 2026-01-01  daily ->1

After the name come the link names that are no note (tags, accounts,
dangling links) and ->N, the number of newer notes it links to: a link
forward in time draws no line, as no commit points at a later one.

    --linked   leave out notes no link joins to another note
    --json     one object per line: "graph", and on a note's own row
               "note" with its path, name, date, parents and children
               (as row numbers), refs and forward count

The lanes are git's (plc-graph/tests/oracle.rs compares them with
git log --graph --no-graph-indent); notes are read and linked the way
plc-lsp reads them.

-------------------------------------------------------------------------------
PLC-LSP
-------------------------------------------------------------------------------

A language server for the vault's markdown, a separate binary that speaks
LSP over stdio:

    > cargo install --path plc-lsp   # → ~/.cargo/bin/plc-lsp

It finds the vault the way plc does (PALACE_DIR, then .plcrc), falling
back to the editor's workspace root, and indexes every .md note outside
hidden directories.

    definition    on a link: the note it names; @note#Heading and
                  @note#^block land on that line, [[#Heading]] stays in
                  the current note. A name with no note but declared in
                  plc ledger's config (@revolut, #food/groceries) lands on
                  its declaration.
    references    on a link: every link to the same target; anywhere
                  else: the current note's backlinks.
    rename        on a link: the note it names; anywhere else: the current
                  one, and each link to it, as plc mv does. The editor makes
                  the edits, so save all after. Offered only to one that can
                  rename files.
    highlight     each link that leads to a note or a declared name, as the
                  semantic token `link`; one that names nothing stays plain.
    completion    after @ or [[, and after # or ~ on a ledger entry: note
                  names as spelled on disk, plus declared accounts and
                  categories.

A link names a note by its file name: the last path segment, without
|alias, #heading or ^block, compared case-insensitively across Unicode and
regardless of how the file system composed the name — the same rule plc
orphans follows. The index tracks open buffers as you type and, when the
editor supports file watching, files changed outside it.
