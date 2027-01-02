# plc ledger — plain-text ledger

`plc ledger` is a plain-text ledger tracker built on the same store as your notes
— think of it as the _Debit & Credit_ app's simplicity with
[Ledger](https://ledger-cli.org/)'s plain-text discipline, sharing one clock and
one link graph with your prose. For the rest of `plc`'s commands, see the
[top-level README](../README.txt).

It is a plugin of `plc`, installed and enabled by itself:

    $ cargo install --path plc-ledger
    $ plc plugin enable ledger
    $ plc plugin enable ledger --as lr      # optional: `plc lr` for short

---

# 1 Fat-free ledger

`plc ledger` keeps your money in the same place as your prose: one small `.md`
file per day, in a tree like that of the daily notes, marked by a `+ledger`
filename postfix and tagged `@ledger`. A _transaction_ is a single line
beginning with `$`. There are no databases, no sync, no lock files — just text
you can read, grep, and edit by hand.

Under the hood it is **double-entry**: money never appears or disappears, it
only moves from one bucket to another, and every transaction sums to zero. You
never have to write the second side — `plc` infers it — but the guarantee is
always checked, so a report can tell you `book : 0.00 OK`.

Three kinds of bucket:

- **`@` accounts** — physical places that hold real money (`@cash`,
  `@bnp`, `@card`). Their balances persist and are your net worth.
- **`#` categories** — ephemeral income sources and expense sinks
  (`#salary`, `#coffee`, `#rent`). Where money comes from and
  goes to.
- **`~` tags** — cross-cutting projects/events (`~japan-trip`), a grouping
  label that is _not_ a money leg.

Accounts, categories, and tags are all links, so they double as nodes
in your notes' link graph (`plc orphans` sees `cash`, `coffee`, `salary`, …).

---

# 2 Tutorial

Point `plc` at a vault and scaffold it (skip if you already have one):

    $ export PALACE_DIR=~/vault
    $ plc init
    init: ~/vault — 5 created, 0 already present (5 dirs)

Record a few transactions. `plc ledger add` formats the line, writes it into
today's ledger, and prints the file's path:

    $ plc ledger add 3000 opening balance -a bnp -c opening --income
    ~/vault/notes/management/ledger/2026/07/2026-07-19+ledger.md
    $ plc ledger add 2400 July pay -a bnp -c salary --income
    ~/vault/notes/management/ledger/2026/07/2026-07-19+ledger.md
    $ plc ledger add 200 ATM -a bnp --to cash
    ~/vault/notes/management/ledger/2026/07/2026-07-19+ledger.md
    $ plc ledger add 4.50 Blue Bottle -a cash -c coffee
    ~/vault/notes/management/ledger/2026/07/2026-07-19+ledger.md

That leaves one file on disk, seeded with a note header and holding four
transactions (the accounting on the head line, the memo indented below):

    ada 2026-07-19 09:00:00 +0200

    @ledger

    $ 2026-07-19 09:00:01 +0200 +3000.00 EUR  @bnp #opening
        opening balance
    $ 2026-07-19 09:00:02 +0200 +2400.00 EUR  @bnp #salary
        July pay
    $ 2026-07-19 09:00:03 +0200 200.00 EUR  @bnp > @cash
        ATM
    $ 2026-07-19 09:00:04 +0200 -4.50 EUR  @cash #coffee
        Blue Bottle

## 2.1 The balance / summary report

    $ plc ledger report

      Ledger — 4 transaction(s) across 1 ledger file(s)

      EUR
        income   : 5400.00
        expenses : 4.50
        net      : +5395.50
        book     : 0.00  OK

        by account
          bnp               +5200.00
          cash              +195.50

        by category
          coffee            +4.50
          opening           -3000.00
          salary            -2400.00

Physical accounts show what you hold (`bnp +5200.00`, `cash +195.50`). Income
sources show negative — that is normal double-entry: `salary -2400` means
€2400 was drawn _from_ your employer into your accounts. `book : 0.00 OK`
confirms every leg cancels. Accounts that net to zero (a settled or closed
account) are hidden from `by account`; categories always list in full.

## 2.2 The register report

`plc ledger reg` lists transactions in date order with a running net-worth total
(income `+`, expense `-`, transfers net to zero):

    $ plc ledger reg

      Register — 4 transaction(s)

      2026-07-19     +3000.00 EUR     +3000.00  @bnp #opening  opening balance
      2026-07-19     +2400.00 EUR     +5400.00  @bnp #salary  July pay
      2026-07-19       200.00 EUR     +5400.00  @bnp > @cash  ATM
      2026-07-19        -4.50 EUR     +5395.50  @cash #coffee  Blue Bottle

Add a search term to narrow it — `plc ledger reg -g coffee` shows only
transactions touching `coffee`, with a running total of just those.

## 2.3 The balance snapshot

`plc ledger balance` (alias `bal`) is a compact "where do I stand" view — net
worth, income/expense/net, non-zero account balances, and the most recent
transactions:

    $ plc ledger bal

      Balance — 4 transaction(s)

      EUR
        net worth : +5395.50
        in +5400.00  out -4.50  net +5395.50

        accounts
          bnp               +5200.00
          cash              +195.50

        last 4
        2026-07-19        -4.50 EUR  @cash #coffee  Blue Bottle
        2026-07-19       200.00 EUR  @bnp > @cash  ATM
        2026-07-19     +2400.00 EUR  @bnp #salary  July pay
        2026-07-19     +3000.00 EUR  @bnp #opening  opening balance

`-n N` sets how many recent transactions to show (default 5); it takes the same
`-g PATTERN` / `--cleared` / date filters as `report` and `reg`, so
`plc ledger bal -g rent -n 3` shows your rent standing plus the last three
rent moves.

---

# 3 Keeping the journal

## 3.1 Anatomy of a transaction line

    $ ^09c1bce0826d 2026-07-18 09:30:00 +0200 * -4.50 EUR  @cash #coffee = 195.50 EUR ~trip
    │ └─── id ────┘ └── timestamp ──────────┘ │ └amt┘ └cur┘ └─account─┘ └category┘ └─assertion─┘ └─tag─┘
    └ marks the line a transaction            │
                                              └ state: * cleared, ! pending

Every field except the amount and one account is optional. In order:

- **`$`** — a leading `$` (then a space) marks the line as a transaction; any
  other line is prose and is ignored.
- **`^id`** — a stable 12-hex short hash (git-commit style), a durable handle for
  a single transaction. `plc ledger add` seeds it from the transaction's content
  (re-seeded when an identical transaction already holds that id) and then
  **freezes** it: editing the line later does not change the id. Legacy
  lines have none until `plc doctor` backfills them. See §7.1.
- **timestamp** — `YYYY-MM-DD HH:MM:SS ±ZZZZ`, the same format as the note
  stamp line. `plc ledger add` stamps _now_ by default; omit it and the
  transaction inherits the ledger file's day.
- **state** — `*` cleared or `!` pending (reconciliation); omitted = uncleared.
- **amount** — a decimal. `-` is an outflow (expense), `+` an inflow (income);
  a transfer uses a bare magnitude. On the `add` command line the amount may be
  an arithmetic expression — `plc ledger add '3*4.50+1'` books 14.50 (§5.4).
- **currency** — an optional ISO code; defaults to `$PLC_CURRENCY`, else `EUR`.
  Reports subtotal per currency (there is no FX conversion).
- **`@account`** — the account (required).
- **`#category`** for an expense/income, **or** **`> @account2`** for
  a transfer.
- **`= <balance> [CUR]`** — an optional balance assertion (§5.3).
- **`~tag`** — zero or more project/event tags (§4.3), nested with `/`.
- **memo** — free text, always rendered on its own indented line below the head
  (§5.1).

Names are lowercased and may nest with `/`; a `|alias`, `#heading`, or `^block`
suffix is dropped, and spaces become `_`. So `-a 'Bank/My Checking'` is stored
as `@bank/my_checking`.

The older `@[[account]]`, `#[[category]]` and `~[[tag]]` still parse, and
`plc ledger fmt` rewrites them. A name that can't stand bare keeps its brackets:
one with parentheses, or with no letter (`#[[401]]`), so that a memo's `#3` is
never a category. In an entry whose account is bracketed, a bare `#` or `~` is
memo, as it always was.

## 3.2 Where money comes from

Every transaction is a move between two buckets that nets to zero. You write
one side; `plc` supplies the other.

An **expense** — money leaves an account, lands in a category:

    $ plc ledger add 4.50 Blue Bottle -a cash -c coffee
    #  → -4.50 EUR  @cash #coffee     (cash -4.50, coffee +4.50)

**Income** — money comes from a source category into an account:

    $ plc ledger add 2400 July pay -a bnp -c salary --income
    #  → +2400.00 EUR  @bnp #salary   (salary -2400 from outside, bnp +2400)

A **transfer** — money moves between two of your own accounts (net worth
unchanged):

    $ plc ledger add 200 ATM -a bnp --to cash
    #  → 200.00 EUR  @bnp > @cash     (bnp -200, cash +200)

When you first start, seed each account's balance with an opening-balance
income from an `opening` (equity) category — that is where your existing money
"comes from":

    $ plc ledger add 3000 opening -a bnp -c opening --income

## 3.3 Back-dating and reconciliation

`plc ledger add` writes into the ledger for the transaction's own day (from
`--date`, else today) and stamps _now_ unless told otherwise. Override the
instant with `--date` (a full timestamp, or a bare `YYYY-MM-DD` = local
midnight), and mark reconciliation state with `--cleared` / `--pending`:

    $ plc ledger add 900 rent -a bnp -c rent --date 2026-07-01 --cleared
    #  → $ 2026-07-01 00:00:00 +0200 * -900.00 EUR  @bnp #rent

A back-dated entry lands in _its own_ day's file
(`.../2026/07/2026-07-01+ledger.md`), not today's — so bulk history imports
file each transaction where it belongs.

## 3.4 Symbolic shorthand (`-T`)

Instead of `-a`/`-c`/`--to`/`--income`/`--assert`, you can draw the transaction
with a single `-T SPEC`, where the arrow shows which way the money flows:

    $ plc ledger add 5000 pay   -T "revolut <- salary"     # income  (from a category)
    $ plc ledger add 11   lunch -T "revolut -> food/out"   # expense (into a category)
    $ plc ledger add 200  atm   -T "revolut -> cash"       # transfer (to an account)
    $ plc ledger add check     -T "revolut = 2300"        # balance assertion (no AMOUNT)

The kind is derived from which side is an **account** vs a **category**:
account → category is an expense, category → account is income, account →
account is a transfer. A name is an account when it is a declared account or
written `@name`, a category when `#name` or a bare undeclared name.

The spec is **associative** — either side may be the account, so these are the
same expense:

    -T "revolut -> taxi"        ==        -T "taxi <- revolut"

`-T` is shorthand for the flag form (`-a revolut -c salary --income`); the two
can't be mixed on one command. Source and destination must differ — a transfer
to the same account is rejected.

---

# 4 Structuring your ledgers

## 4.1 Accounts vs. categories

Ask _"is this a place my money actually lives?"_ If yes it is an `@` account
(you could count it); if it is only _what the money was for_, it is a `#`
category. Net worth is the sum of your `@` accounts; the `#` side is your cash
flow. A debt you owe is just an `@` account with a negative balance.

## 4.2 Hierarchy with `/`

Accounts, categories, and tags nest with `/`, and reports roll children up into
their parent:

    $ plc ledger add 60 -a bank/checking -c food/groceries
    $ plc ledger add 25 -a bank/checking -c food/dining
    $ plc ledger report

        by category
          food              +85.00
            dining          +25.00
            groceries       +60.00

`--depth N` caps the tree; `plc ledger report --depth 1` folds the children back
into `food +85.00`.

## 4.3 Projects and events (`~`)

A `~` tag groups spending that cuts across accounts and categories — a trip, a
renovation, a client. It is an attribute, not a money leg, so it never affects
the balance. Add one or more with `-p` (repeatable):

    $ plc ledger add 80 ramen -a card -c food -p japan-trip/food
    $ plc ledger add 300 hotel -a card -c lodging -p japan-trip/lodging
    $ plc ledger report

        by project
          japan-trip        +380.00
            food            +80.00
            lodging         +300.00

---

# 5 Advanced entries

## 5.1 The memo sits on its own line

The `$` head line carries the whole **accounting** — date, amount, account,
category (or transfer destination), balance assertion, and `~` tags — always
together on one line, so `@account` and `#category` never separate. The **memo**
always drops to its own indented line below; a long memo wraps at 79 columns.
The vault is reflowed to 79 columns, but `+ledger` files are excluded from
reflow, so the accounting head can run long when it has to.

    $ plc ledger add 11 takos -a revolut -c food/out

    $ 2026-07-19 16:39:34 +0200 -11.00 EUR  @revolut #food/out
        takos

Tags stay up on the head with the rest of the accounting:

    $ 2026-07-19 18:20:00 +0200 -4.50 EUR  @cash #coffee ~japan-trip
        airport latte before the long flight home

A memo line that would open with ledger syntax (`$`, `=`, `#`, `~`) or
with `\` is written with a leading `\`, which the parser drops, so memo text
is never read back as accounting.

`plc ledger fmt` re-renders every ledger file into this canonical layout — handy
after bulk edits or an import. It rewrites only files that change; `--check`
reports what would change without touching anything, and exits 1 if anything
would.

## 5.2 Splitting one payment across categories

Split a single payment with `--split CAT=AMOUNT` (repeatable); the legs must
sum to the total:

    $ plc ledger add 90 Costco -a card --split food=60 --split household=25 --split tax=5

    $ 2026-07-19 12:09:45 +0200 -90.00 EUR  @card
        #food  -60.00 EUR
        #household  -25.00 EUR
        #tax  -5.00 EUR
        Costco

The report distributes the payment across all three categories while the book
still balances.

## 5.3 Balance assertions

A **balance assertion** is a checkpoint: it records what an account's balance
*should* be at a point in time, so `check` can catch drift. It moves no money —
no amount, no category — just the account and the asserted balance. Use the
`--assert` flag, where the AMOUNT you pass is the balance:

    $ plc ledger add 212.94 balance check -a edenred --assert
    #  → $ ^b20919fe513b 2026-08-01 21:15:24 +0200 @edenred = 212.94 EUR
    #        balance check

The symbolic form needs no AMOUNT: `plc ledger add -T "edenred = 212.94"`. A checkpoint
is excluded from every report/register total (it's a marker, not a flow), but
`check` still verifies it.

An assertion may also ride on a real transaction as a trailing `= <balance>`
(asserting the account's balance right after it):

    $ plc ledger add 4.50 coffee -a cash -c coffee   # then hand-add ` = 195.50 EUR`

> Older ledgers asserted with a redundant zero-amount transaction
> (`$ 0 EUR @acct = X`). `plc ledger fmt` (and `plc doctor --fix`) rewrite
> those to the clean amount-less checkpoint line, keeping each `^id`.

`plc ledger check` replays every transaction in time order (by day, then by
timestamp within the day) and verifies each assertion:

    $ plc ledger check
      1 balance assertion(s) OK

    $ plc ledger check        # if the books have drifted
    ledger: 1 check(s) failed:
      2026-07-19  @cash: expected +999.00 EUR, got +185.50

A line that opens with `$` but does not parse (a typo such as `4,50` or `eur`)
would otherwise be read as prose and drop out of every total, so `check` fails
on it too, naming the file and line:

      2026/07/2026-07-19+ledger.md:7: unparsed $ line: $ -4,50 EUR @cash

Once the books check out, `--mark` records where you stand: it appends one
checkpoint per non-zero account (per currency) at its current balance, stamped
now in today's ledger, so the next `check` catches any drift from here. It
refuses while any check fails, and `undo` takes the checkpoints back one by one.

    $ plc ledger check --mark
      11 balance assertion(s) OK
      marked  $ ^0c1d… 2026-12-07 16:40:00 +0100 @revolut = 5064.02 EUR

## 5.4 Arithmetic in the amount

The `AMOUNT` argument (and each `--split` leg) may be an arithmetic expression
— `+ - * / ( )` over decimals, computed exactly and rounded half away from
zero to the cent — so you can total a receipt or split a bill inline. The
result must be positive (direction comes from the flags, never a sign):

    $ plc ledger add '3*4.50+1' lunch -a cash -c food       # → 14.50
    $ plc ledger add 90 shop -a card --split food=60 --split 'house=90-60'

---

# 6 Reports

    plc ledger report  [DD MM YY]    summary: net, by account / category / project
    plc ledger reg     [DD MM YY]    chronological register + running total
    plc ledger balance [DD MM YY]    net worth, account balances, recent (alias bal)
    plc ledger check   [--strict]    verify balance assertions (and declarations)
                       [--mark]      … then checkpoint every current balance
    plc ledger fmt     [--check]     reformat every ledger file in place

`-g PATTERN` keeps transactions whose account, category, split leg, tag, or
memo contains it (case-insensitive; repeated, a transaction matching any one is
kept). `report`, `reg`, and `balance` share these filters, and cover all
time without them:

    DD [MM [YY]]          a day, month (- MM YY) or year (- - YY), as
                          plc stat takes it
    --since YYYY-MM-DD    --until YYYY-MM-DD    (instead of a date)
    --cleared             --pending
    --depth N             (report only: cap the tree)

For example, July's dining, cleared only:

    $ plc ledger report - 07 26 -g food/dining --cleared

`plc ledger stat` brings the `plc stat` calendar heatmap / line-plot to daily
**spend**, and takes the same date and `-f` (see the README's `stat` section);
`--of income|net` switches what it measures, `-g PATTERN` filters:

    plc ledger stat                    today: its transactions
    plc ledger stat -                  this month
    plc ledger stat 27 09 25           27 Sep 2025: its transactions, largest first
    plc ledger stat - 09 25 -g coffee  September 2025's coffee
    plc ledger stat - - 25 -f plot     2025 as a line chart

---

# 7 A declared vocabulary (typo guard)

Declare the accounts and categories you actually use, and `plc ledger add` will
refuse an undeclared one — so `-c cofee` is caught instead of silently creating
a bogus category. Accounts and categories are the same essence (named ledger
buckets), so one command — `plc ledger account` (alias `acc`) — manages both:
`--physical` for accounts (`@`), `--ephemeral` for categories (`#`). Declarations
live in the config (see §9):

    plc ledger account                          list every declared account + category
    plc ledger account -a cash bnp --physical   add account(s)
    plc ledger account -a coffee --ephemeral    add category(ies)
    plc ledger account -d bnp --physical        delete
    plc ledger account -r revolut rev --physical rename @revolut → @rev everywhere
    plc ledger account --import                 seed from every name used in ledgers
                                             (add --physical/--ephemeral for one kind)

`-r/--rename OLD NEW` rewrites the name in **every transaction across all
ledgers** and in the config, keeping each transaction's frozen `^id` (the id is
a handle, not a checksum, so it survives the change).

Once a set is non-empty it is enforced; an unknown name is rejected:

    $ plc ledger add 4.50 latte -a cash -c cofee
    ledger: undeclared name(s) — declare them or pass -n to add now:
      #cofee  (plc ledger account -a cofee --ephemeral)

Pass `-n/--new` to declare the name on the fly and add in one go. An empty set
means "not enforced yet", so fresh vaults and bulk imports keep working; run
`--import` once to adopt everything you already use.

A name can't be declared as **both** an account and a category — `account`
rejects the second, and no single transaction may use the same name on both
legs (`@revolut` with `#revolut`). `plc doctor` flags any pre-existing
clash.

`plc ledger check --strict` reports the same undeclared names across the whole
journal at once (reading the config plus any in-file `account NAME` /
`category NAME` / `commodity CODE` directive lines; the default currency
counts as declared):

    $ plc ledger check --strict
    ledger: 2 check(s) failed:
      undeclared account: @card
      undeclared category: #food

## 7.1 `plc doctor`

`doctor` compares the config (§9) against the names actually used in your
ledgers and reports what's off, with a repair command for each finding:

    $ plc doctor
      ! 1 categories used but not declared:
          #transport  (plc ledger account -a transport --ephemeral)
      ! 1 categories declared but never used (typo/stale?):
          #rent  (plc ledger account -d rent --ephemeral)
      ! no default currency in ~/.plc/palace/ledger.conf — ledgers use EUR
      · accounts: guard off (12 used, none declared) — `plc ledger account --import --physical`

It also backfills any transaction still missing a stable `^id` (§3.1) — an entry
imported or hand-written before ids existed — seeding a frozen git-style hash
onto each:

    $ plc doctor
      ! 2 transaction(s) missing a stable id
          assign them: plc doctor --fix (frozen git-style ^id)

`plc doctor --fix` applies the safe repairs — importing undeclared names into an
already-active guard, setting the default currency (to what amounts without one
are read as already, else the one used most), and assigning the missing ids —
while leaving judgement calls (an unused declaration might be a typo *or* a real
bucket you've yet to use, and two transactions sharing an id must be told apart
by hand) for you to resolve with the printed command.

Neither it nor `plc ledger fmt` ever changes what an entry says: one that plc
can read but not write back the same, such as a transfer with a `#fee` leg,
stays as you wrote it, and `plc ledger edit` leaves it to you.

---

# 8 Recent activity, editing, and undo

`~/.plc/<vault>/last-transactions` is an always-current cache of your recent
transactions, rebuilt from the ledgers on every `add` / `edit` / `last` /
`undo` (self-creating, so it covers all history — imports and hand-edits
included — and never goes stale). It is per machine, outside the vault.

`plc ledger last` shows the latest transactions by date, newest first:

    $ plc ledger last -n 3         # the 3 latest-dated

## 8.1 Editing a transaction by its id

Every transaction carries a stable `^id` (§3.1). `plc ledger edit <ID>` targets one
by that id — a **unique prefix is enough**, exactly like a git short hash. Its
frozen id does **not** change when you edit it, so the handle stays valid.

With no flags it just prints the transaction's `path:line`, so the shell wrapper
can open it in `$EDITOR`:

    $ plc ledger edit 85b4d8
    …/2026/07/2026-07-20+ledger.md:7

With field flags it rewrites the entry in place (same flags as `add`) and prints
the file path:

    $ plc ledger edit 85b4d8 --amount 12.50 --memo "team lunch" --cleared
    $ plc ledger edit 85b4d8 --category food/out          # recategorize
    $ plc ledger edit 85b4d8 --to savings                 # turn it into a transfer

A `--date` that lands on a different day moves the entry into that day's ledger
file; a bare `YYYY-MM-DD` keeps the entry's time of day. An ambiguous prefix (or an unknown id) is reported rather than guessed; a
split's total can't be changed this way (edit its legs in the file instead).

## 8.2 Deleting a transaction

`plc ledger rm <ID>` deletes a transaction by its id (a unique prefix, git-style)
— the general form of undo, for any transaction rather than only the last added:

    $ plc ledger rm 85b4d8

`plc ledger undo` removes the transaction most recently written by `add` —
not the latest-dated one, so undoing a back-dated entry works — and repeated
calls step further back. The order is kept in `~/.plc/<vault>/added`; ids that
`rm` already removed are skipped. Both locate the entry by its id after
re-parsing the file, so they still work after a `fmt` reflow or a hand-edit.

---

# 9 Settings (`~/.plc/<vault>/ledger.conf`)

Per-vault settings live in a plain-text file at `~/.plc/<vault>/ledger.conf`,
where `<vault>` is the name of the vault's directory. They are this machine's,
and not tracked with the vault. Older plc had them in
`<PALACE_DIR>/.plc/config`, then in `~/.plc/<vault>/config`: those are used
until `plc doctor --fix` moves them, and no longer once there is a
`ledger.conf`. The file is hand-editable or managed by `plc ledger account`:

    # plc settings
    currency = EUR

    [categories]
    food/groceries
    rent

    [accounts]
    revolut
    cash

`currency` is the vault default when a transaction omits one; the full
precedence is `--cur` > `$PLC_CURRENCY` > config > `EUR`. The
`[categories]` / `[accounts]` sections are the declared vocabulary from §7.

---

# 10 Command reference

    plc ledger                       seed/print today's ledger path (open it yourself)
    plc ledger add AMOUNT [MEMO…]    append a transaction (files it in its day)
      -a, --account ACCOUNT       the account (required unless -T supplies it)
      -T, --txn SPEC              symbolic shape: `A -> B` / `A <- B` / `A = N`
                                  (replaces -a/-c/--to/-i/--assert; see §3.4)
      -c, --category CATEGORY     expense/income category
          --to ACCOUNT            transfer destination (instead of a category)
          --split CAT=AMOUNT      split across categories (repeatable; must sum)
      -i, --income                inflow (default is an expense/outflow)
      -n, --new                   declare any new account/category used here
          --cur CUR               currency (default: see §9)
      -p, --project TAG           project/event tag, nested with `/` (repeatable)
      -d, --date WHEN             YYYY-MM-DD or a full timestamp (default: now)
          --cleared / --pending   reconciliation state
          --assert                record a balance checkpoint: AMOUNT is the
                                  asserted balance, account only (§5.3)
      (AMOUNT may be an arithmetic expression — §5.4)
    plc ledger edit ID [flags]       edit a txn by its ^id (unique prefix; §8.1)
      (no flags)                  print its path:line for an editor
      --amount / --memo / -a / -c / --to / -i / --expense / --cur /
      -p / --no-projects / -d / --cleared / --pending / --uncleared /
      --assert / --no-assert      change that field in place (id stays frozen)
    plc ledger report  [DD MM YY]    summary report         (+ filters, --depth)
    plc ledger reg     [DD MM YY]    chronological register (+ filters)
    plc ledger balance [DD MM YY]    net-worth snapshot      (+ filters, -n N)
    plc ledger check   [--strict]    verify assertions (+ undeclared names)
    plc ledger fmt     [--check]     reformat every ledger file in place
    plc ledger stat    [DD MM YY]    spend calendar/plot/stats (see README)
    plc ledger account [NAME…]       list/manage the vocabulary   (alias: acc)
      -a, --add                   add the named entries
      -d, --delete                delete the named entries
      -r, --rename OLD NEW        rename across all ledgers + config (keeps ^ids)
      --physical                  operate on accounts (@)
      --ephemeral                 operate on categories (#)
          --import                seed from names already used in ledgers
    plc ledger last  [-n N]          the latest transactions by date
    plc ledger undo                  remove the transaction last added
    plc ledger rm ID                 remove a transaction by its ^id (§8.2)

    plc doctor        [--fix]        vault health check (top-level; §7.1)

## Storage

Transactions live in one file per day, in a tree of their own:

    $PALACE_DIR/notes/management/ledger/YYYY/MM/YYYY-MM-DD+ledger.md

Before 0.1.49 they were in `notes/management/daily`, beside the daily notes.
While one is there, `plc ledger` does nothing but say so, since a day could end
up in two files; this moves them, and links to them still hold:

    $ plc doctor --fix

That run repairs nothing else of the ledger's: it lists that for the next. One
whose place is taken stays where it is: merge the two by hand. `plc doctor`
also names any `+ledger.md` elsewhere in the vault, which `plc ledger` never
reads.

Each file is an ordinary note (stamped header + `@ledger` tag) whose body is
transaction lines. `plc` only ever appends; edit the files freely by hand.
Settings and the recent-transaction log are this machine's, in
`~/.plc/<vault>/`.

## Environment

    PALACE_DIR    the vault root (else `vault` in `~/.plc/.plcrc`)
    PLC_CURRENCY  default currency, overriding the config (default: EUR)
