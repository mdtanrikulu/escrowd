//! Property tests for every invariant in INVARIANTS.md.
//!
//! Most of them drive the engine row by row. I12, I13 and one half of I4 need the parser and the
//! output too, so they put a whole file through `escrowd::run`, like the binary does.

use std::collections::{BTreeMap, BTreeSet};

use escrowd::account::Account;
use escrowd::engine::{Engine, Outcome, Reason};
use escrowd::error::BadRow;
use escrowd::money::Money;
use escrowd::transaction::{ClientId, Kind, Transaction, TxId};
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;

use model::Model;

/// How many random files each test tries.
const CASES: u32 = 1_000;

/// The random rows never use this id.
const UNUSED_TX: TxId = 0;

const HEADER: &[u8] = b"type,client,tx,amount\n";

/// A row in plain numbers. Amounts are ten-thousandths.
#[derive(Debug, Clone, Copy)]
struct Row {
    client: ClientId,
    tx: TxId,
    action: Action,
}

#[derive(Debug, Clone, Copy)]
enum Action {
    Deposit(i64),
    Withdrawal(i64),
    Dispute,
    Resolve,
    Chargeback,
}

/// A second, much simpler version of the rules. It never uses the engine, Account or Money.
/// It keeps plain lists and adds everything up from scratch every time.
mod model {
    use std::collections::BTreeSet;

    use super::{Action, Row};

    #[derive(Clone, Default)]
    pub struct Model {
        pub clients: BTreeSet<u16>,
        deposits: Vec<Deposit>,
        withdrawals: Vec<Withdrawal>,
    }

    #[derive(Clone)]
    struct Deposit {
        client: u16,
        tx: u32,
        amount: i64,
        status: Status,
    }

    #[derive(Clone)]
    struct Withdrawal {
        client: u16,
        tx: u32,
        amount: i64,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Status {
        Normal,
        Disputed,
        ChargedBack,
    }

    impl Model {
        pub fn apply(&mut self, row: Row) {
            let Row { client, tx, action } = row;
            let duplicate = self.deposits.iter().any(|d| d.tx == tx)
                || self.withdrawals.iter().any(|w| w.tx == tx);
            let locked = self.has_chargeback(client);
            if duplicate && matches!(action, Action::Deposit(_) | Action::Withdrawal(_)) {
                return;
            }
            // Only an overflow can still make the row bad, and then the client is already here.
            self.clients.insert(client);
            match action {
                Action::Deposit(amount) => {
                    if !locked {
                        let status = Status::Normal;
                        self.deposits.push(Deposit {
                            client,
                            tx,
                            amount,
                            status,
                        });
                        if !self.fits(client) {
                            self.deposits.pop();
                        }
                    }
                }
                Action::Withdrawal(amount) => {
                    if !locked && self.available(client) >= i128::from(amount) {
                        self.withdrawals.push(Withdrawal { client, tx, amount });
                    }
                }
                Action::Dispute if !locked => {
                    self.change(client, tx, Status::Normal, Status::Disputed);
                    if !self.fits(client) {
                        self.change(client, tx, Status::Disputed, Status::Normal);
                    }
                }
                Action::Dispute => {}
                Action::Resolve => self.change(client, tx, Status::Disputed, Status::Normal),
                Action::Chargeback => {
                    self.change(client, tx, Status::Disputed, Status::ChargedBack);
                }
            }
        }

        /// The sum of the client's deposits that are in dispute.
        pub fn held(&self, client: u16) -> i128 {
            self.deposited(client, Status::Disputed)
        }

        /// Accepted deposits, minus withdrawals, minus charged back deposits.
        pub fn total(&self, client: u16) -> i128 {
            let accepted: i128 = self.deposits_of(client).map(|d| i128::from(d.amount)).sum();
            accepted - self.withdrawn(client) - self.deposited(client, Status::ChargedBack)
        }

        pub fn has_chargeback(&self, client: u16) -> bool {
            self.deposits_of(client)
                .any(|d| d.status == Status::ChargedBack)
        }

        /// Every open dispute: the client and the tx id.
        pub fn open_disputes(&self) -> Vec<(u16, u32)> {
            let open = self
                .deposits
                .iter()
                .filter(|d| d.status == Status::Disputed);
            open.map(|d| (d.client, d.tx)).collect()
        }

        fn available(&self, client: u16) -> i128 {
            self.deposited(client, Status::Normal) - self.withdrawn(client)
        }

        fn deposits_of(&self, client: u16) -> impl Iterator<Item = &Deposit> {
            self.deposits.iter().filter(move |d| d.client == client)
        }

        fn deposited(&self, client: u16, status: Status) -> i128 {
            let matching = self.deposits_of(client).filter(|d| d.status == status);
            matching.map(|d| i128::from(d.amount)).sum()
        }

        fn withdrawn(&self, client: u16) -> i128 {
            let own = self.withdrawals.iter().filter(|w| w.client == client);
            own.map(|w| i128::from(w.amount)).sum()
        }

        /// True if all three balances fit an i64.
        fn fits(&self, client: u16) -> bool {
            [
                self.available(client),
                self.held(client),
                self.total(client),
            ]
            .iter()
            .all(|balance| i64::try_from(*balance).is_ok())
        }

        /// Changes one deposit's status, if it belongs to the client and has the old status.
        fn change(&mut self, client: u16, tx: u32, from: Status, to: Status) {
            for deposit in &mut self.deposits {
                if deposit.client == client && deposit.tx == tx && deposit.status == from {
                    deposit.status = to;
                }
            }
        }
    }
}

// Random files

/// Small amounts, and some at the i64 limit.
fn amounts() -> impl Strategy<Value = i64> {
    prop_oneof![
        3 => 1..=50_000i64,
        1 => prop::sample::select(vec![i64::MAX, i64::MAX - 1, i64::MAX / 2]),
    ]
}

/// Up to 80 rows for 3 clients and 9 tx ids, so rows keep running into each other.
fn files() -> impl Strategy<Value = Vec<Row>> {
    prop::collection::vec(rows(), 1..=80)
}

/// Each id has a usual client: 1, 11 and 21 are client 1's, 2, 12 and 22 are client 2's, and so
/// on. Most rows stick to that, so disputes often hit a real deposit. The rest pick any client.
fn rows() -> impl Strategy<Value = Row> {
    let actions = prop_oneof![
        4 => amounts().prop_map(Action::Deposit),
        3 => amounts().prop_map(Action::Withdrawal),
        4 => Just(Action::Dispute),
        2 => Just(Action::Resolve),
        2 => Just(Action::Chargeback),
    ];
    let any_client = prop_oneof![5 => Just(None), 1 => (1..=3u16).prop_map(Some)];
    (1..=3u16, 0..=2u32, any_client, actions).prop_map(|(usual, group, any, action)| {
        let client = any.unwrap_or(usual);
        let tx = group * 10 + u32::from(usual);
        Row { client, tx, action }
    })
}

/// Rows that are bad by a C or M rule. Only one thing is wrong with each, so if it were applied
/// anyway, it would usually change something.
fn bad_lines() -> impl Strategy<Value = Vec<u8>> {
    let line = prop::sample::select(vec![
        "deposit,CLIENT,TX,5,",                   // C3
        "Deposit,CLIENT,TX,5",                    // C4
        "refund,CLIENT,TX,5",                     // C4
        "deposit,+CLIENT,TX,5",                   // C5
        "deposit,65537,TX,5",                     // C5, client 1 if it wrapped around
        "deposit,CLIENT,4294967297,5",            // C5, tx 1 if it wrapped around
        "dispute,CLIENT,-TX,",                    // C5
        "   ",                                    // C7
        "\"deposit\",CLIENT,TX,5",                // C9
        "deposit,CLIENT,TX,\"5",                  // C9
        "deposit,CLIENT,TX,1.00000",              // M3
        "deposit,CLIENT,TX,1e3",                  // M4
        "deposit,CLIENT,TX,0",                    // M5
        "withdrawal,CLIENT,TX,-5",                // M5
        "withdrawal,CLIENT,TX,",                  // M6
        "deposit,CLIENT,TX",                      // M6
        "deposit,CLIENT,TX,922337203685477.5808", // M8
    ]);
    let line = (line, 1..=3u16, 0..=2u16).prop_map(|(line, client, group)| {
        let tx = group * 10 + client;
        let line = line.replace("CLIENT", &client.to_string());
        line.replace("TX", &tx.to_string()).into_bytes()
    });
    // C6: any row at all, with a broken byte at the end.
    let unreadable = rows().prop_map(|row| [csv_line(row).as_bytes(), b"\xff"].concat());
    prop_oneof![8 => line, 1 => unreadable]
}

/// Random bytes, whole characters like `é` or `€`, and bytes that mean something in a file.
///
/// The characters matter, because random bytes alone are almost never valid text beyond ASCII.
fn noise(max: usize) -> impl Strategy<Value = Vec<u8>> {
    let meaningful = prop::sample::select(b",\n\r .-+\"0159".to_vec());
    let piece = prop_oneof![
        any::<u8>().prop_map(|byte| vec![byte]),
        any::<char>().prop_map(|character| character.to_string().into_bytes()),
        meaningful.prop_map(|byte| vec![byte]),
    ];
    prop::collection::vec(piece, 0..=max).prop_map(|pieces| pieces.concat())
}

/// Pure noise, noise after a good header, and normal files with pieces replaced by noise.
///
/// Pure noise almost never gets past the header, so most cases are one of the other two.
fn bytes() -> impl Strategy<Value = Vec<u8>> {
    let after_header = noise(300).prop_map(|noise| [HEADER, &noise].concat());
    let damage = prop::collection::vec((any::<Index>(), 0..=3usize, noise(3)), 1..=20);
    let good_line = rows().prop_map(|row| csv_line(row).into_bytes());
    let lines = prop::collection::vec(prop_oneof![8 => good_line, 1 => bad_lines()], 1..=80);
    let damaged = (lines, damage).prop_map(|(lines, damage)| {
        let mut file = csv_file(lines);
        for (start, length, noise) in damage {
            let start = start.index(file.len());
            let end = file.len().min(start + length);
            file.splice(start..end, noise);
        }
        file
    });
    prop_oneof![1 => noise(300), 2 => after_header, 4 => damaged]
}

// Helpers

fn decimal(units: i64) -> String {
    format!("{}.{:04}", units / 10_000, units % 10_000)
}

fn money(units: i64) -> Money {
    Money::parse_amount(&decimal(units)).unwrap()
}

fn csv_line(row: Row) -> String {
    let (kind, amount) = match row.action {
        Action::Deposit(amount) => ("deposit", decimal(amount)),
        Action::Withdrawal(amount) => ("withdrawal", decimal(amount)),
        Action::Dispute => ("dispute", String::new()),
        Action::Resolve => ("resolve", String::new()),
        Action::Chargeback => ("chargeback", String::new()),
    };
    format!("{kind},{},{},{amount}", row.client, row.tx)
}

/// A header, then one line each.
fn csv_file(lines: impl IntoIterator<Item = impl AsRef<[u8]>>) -> Vec<u8> {
    let mut file = HEADER.to_vec();
    for line in lines {
        file.extend(line.as_ref());
        file.push(b'\n');
    }
    file
}

/// What a whole file prints: stdout, stderr, and whether it finished.
fn output(file: &[u8]) -> (String, String, bool) {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let finished = escrowd::run(file, &mut stdout, &mut stderr).is_ok();
    let [stdout, stderr] = [stdout, stderr].map(|bytes| String::from_utf8(bytes).unwrap());
    (stdout, stderr, finished)
}

/// The reason of every bad row on stderr.
fn reasons(stderr: &str) -> Vec<&str> {
    let rows = stderr.lines().filter(|line| line.starts_with("row "));
    rows.map(|line| line.split_once(": ").unwrap().1).collect()
}

/// The printed amount in ten-thousandths.
fn units(money: Money) -> i128 {
    money.to_string().replace('.', "").parse().unwrap()
}

fn apply(engine: &mut Engine, row: Row) -> Result<Outcome, BadRow> {
    let kind = match row.action {
        Action::Deposit(amount) => Kind::Deposit(money(amount)),
        Action::Withdrawal(amount) => Kind::Withdrawal(money(amount)),
        Action::Dispute => Kind::Dispute,
        Action::Resolve => Kind::Resolve,
        Action::Chargeback => Kind::Chargeback,
    };
    engine.apply(Transaction {
        client: row.client,
        tx: row.tx,
        kind,
    })
}

fn run(rows: &[Row]) -> Engine {
    let mut engine = Engine::new();
    for row in rows {
        // Only the final state matters here.
        let _ = apply(&mut engine, *row);
    }
    engine
}

fn accounts(engine: &Engine) -> BTreeMap<ClientId, Account> {
    engine
        .accounts()
        .map(|(client, account)| (client, account.clone()))
        .collect()
}

/// One row, with the engine before and after it, and the model after it.
struct Step {
    row: Row,
    before: Engine,
    result: Result<Outcome, BadRow>,
    after: Engine,
    model: Model,
}

/// Runs a file row by row, so a test can check the state after every row and not just at the end.
fn steps(rows: &[Row]) -> Vec<Step> {
    let mut engine = Engine::new();
    let mut model = Model::default();
    let mut steps = Vec::new();
    for &row in rows {
        let before = engine.clone();
        let result = apply(&mut engine, row);
        model.apply(row);
        steps.push(Step {
            row,
            before,
            result,
            after: engine.clone(),
            model: model.clone(),
        });
    }
    steps
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(CASES))]

    #[test]
    fn i1_total_is_available_plus_held(rows in files()) {
        for step in steps(&rows) {
            for (_, account) in step.after.accounts() {
                let sum = units(account.available()) + units(account.held());
                prop_assert_eq!(units(account.total()), sum, "after {:?}", step.row);
            }
        }
    }

    #[test]
    fn i2_held_is_the_sum_of_open_disputes(rows in files()) {
        for Step { row, after, model, .. } in steps(&rows) {
            let actual: Vec<_> = after.accounts().map(|(c, a)| (c, units(a.held()))).collect();
            let expected: Vec<_> = model.clients.iter().map(|c| (*c, model.held(*c))).collect();
            prop_assert_eq!(&actual, &expected, "after {:?}", row);
            prop_assert!(actual.iter().all(|(_, held)| *held >= 0), "after {:?}", row);
        }
    }

    #[test]
    fn i3_total_is_deposits_minus_withdrawals_minus_chargebacks(rows in files()) {
        for Step { row, after, model, .. } in steps(&rows) {
            let actual: Vec<_> = after.accounts().map(|(c, a)| (c, units(a.total()))).collect();
            let expected: Vec<_> = model.clients.iter().map(|c| (*c, model.total(*c))).collect();
            prop_assert_eq!(actual, expected, "after {:?}", row);
        }
    }

    #[test]
    fn i4_a_bad_row_changes_nothing(rows in files()) {
        let mut without_bad_rows = Vec::new();
        for step in steps(&rows) {
            if step.result.is_err() {
                prop_assert_eq!(step.before, step.after, "after {:?}", step.row);
            } else {
                without_bad_rows.push(step.row);
            }
        }
        prop_assert_eq!(run(&rows), run(&without_bad_rows));
    }

    #[test]
    fn i4_a_bad_line_in_the_file_changes_nothing(
        rows in files(),
        bad_lines in prop::collection::vec((any::<Index>(), bad_lines()), 1..=10),
    ) {
        let mut lines: Vec<_> = rows.iter().map(|row| csv_line(*row).into_bytes()).collect();
        let (expected, stderr_before, _) = output(&csv_file(&lines));
        for (index, line) in &bad_lines {
            lines.insert(index.index(lines.len() + 1), line.clone());
        }
        let (actual, stderr, finished) = output(&csv_file(&lines));

        prop_assert!(finished);
        prop_assert_eq!(actual, expected);
        // Without this, a line that isn't bad after all could go unnoticed.
        let added = reasons(&stderr).len() - reasons(&stderr_before).len();
        prop_assert_eq!(added, bad_lines.len(), "stderr:\n{}", stderr);
    }

    #[test]
    fn i5_an_ignored_row_changes_nothing_but_can_add_an_empty_account(rows in files()) {
        for step in steps(&rows) {
            let Ok(Outcome::Ignored(_)) = step.result else { continue };
            let mut expected = step.before;
            let is_new = !accounts(&expected).contains_key(&step.row.client);
            if is_new {
                // Any other ignored row must leave the same state behind, like a failed withdrawal.
                let other = Row { tx: UNUSED_TX, action: Action::Withdrawal(1), ..step.row };
                let failed = Ok(Outcome::Ignored(Reason::NotEnoughFunds));
                prop_assert_eq!(apply(&mut expected, other), failed);
                prop_assert_eq!(&accounts(&expected)[&step.row.client], &Account::default());
            }
            prop_assert_eq!(expected, step.after, "after {:?}", step.row);
        }
    }

    #[test]
    fn i6_a_row_only_changes_its_own_client(rows in files()) {
        for step in steps(&rows) {
            let [mut before, mut after] = [accounts(&step.before), accounts(&step.after)];
            before.remove(&step.row.client);
            after.remove(&step.row.client);
            prop_assert_eq!(before, after, "after {:?}", step.row);
        }
    }

    #[test]
    fn i7_only_a_dispute_takes_available_below_zero(rows in files()) {
        for step in steps(&rows) {
            let before = accounts(&step.before);
            for (client, account) in step.after.accounts() {
                let was = before.get(&client).map_or(0, |a| units(a.available()));
                let now = units(account.available());
                if now < 0 && now < was {
                    prop_assert!(matches!(step.row.action, Action::Dispute), "after {:?}", step.row);
                }
            }
        }
    }

    #[test]
    fn i8_locked_means_a_deposit_was_charged_back(rows in files()) {
        for Step { row, after, model, .. } in steps(&rows) {
            for (client, account) in after.accounts() {
                prop_assert_eq!(account.is_locked(), model.has_chargeback(client), "after {:?}", row);
            }
        }
    }

    #[test]
    fn i9_a_locked_account_only_changes_when_an_open_dispute_ends(rows in files()) {
        // For each locked client, the disputes that were open when the lock came.
        let mut open_at_lock: BTreeMap<ClientId, Vec<TxId>> = BTreeMap::new();
        for step in steps(&rows) {
            let Row { client, tx, action } = step.row;
            let after = accounts(&step.after);
            for (locked, open) in &open_at_lock {
                let ends_a_dispute = matches!(action, Action::Resolve | Action::Chargeback)
                    && client == *locked
                    && open.contains(&tx);
                if !ends_a_dispute {
                    let before = accounts(&step.before);
                    prop_assert_eq!(&before[locked], &after[locked], "after {:?}", step.row);
                }
            }
            for (id, _) in after.iter().filter(|(_, account)| account.is_locked()) {
                open_at_lock.entry(*id).or_insert_with(|| {
                    let open = step.model.open_disputes().into_iter();
                    open.filter(|(owner, _)| owner == id).map(|(_, tx)| tx).collect()
                });
            }
        }
    }

    #[test]
    fn i10_an_open_dispute_can_always_end(rows in files()) {
        for step in steps(&rows) {
            for (client, tx) in step.model.open_disputes() {
                for action in [Action::Resolve, Action::Chargeback] {
                    let end = Row { client, tx, action };
                    let result = apply(&mut step.after.clone(), end);
                    prop_assert_eq!(result, Ok(Outcome::Applied), "{:?} after {:?}", end, step.row);
                }
            }
        }
    }

    #[test]
    fn i11_an_amount_survives_printing_and_parsing(
        units in prop_oneof![1..=100_000i64, 1..=i64::MAX],
    ) {
        let text = decimal(units);
        let amount = Money::parse_amount(&text).unwrap();
        let printed = amount.to_string();
        let (_, decimals) = printed.split_once('.').unwrap();

        prop_assert_eq!(&printed, &text);
        prop_assert_eq!(decimals.len(), 4);
        prop_assert_eq!(Money::parse_amount(&printed), Ok(amount));

        let owed = Money::ZERO.checked_sub(amount).unwrap();
        prop_assert_eq!(owed.to_string(), format!("-{text}"));
    }

    #[test]
    fn i12_no_bytes_make_it_panic(file in bytes()) {
        // Any result is fine. A panic fails the test by itself.
        output(&file);
    }

    #[test]
    fn i13_the_same_file_gives_the_same_sorted_output(
        mut rows in files(),
        ids in prop::array::uniform3(prop_oneof![0..=20u16, any::<u16>()]),
    ) {
        // Ids of any length, because 9 comes before 10 as a number but not as text.
        for row in &mut rows {
            row.client = ids[usize::from(row.client) - 1];
        }
        let file = csv_file(rows.iter().map(|row| csv_line(*row)));
        let first = output(&file);
        prop_assert_eq!(&first, &output(&file));

        let accounts = first.0.lines().skip(1);
        let printed: Vec<ClientId> =
            accounts.map(|line| line.split_once(',').unwrap().0.parse().unwrap()).collect();
        prop_assert!(printed.is_sorted_by(|a, b| a < b), "{:?}", printed);
    }

    #[test]
    fn i14_a_client_only_depends_on_its_own_rows(mut rows in files()) {
        // Unique tx ids: keep only the first deposit or withdrawal with each id.
        let mut used = BTreeSet::new();
        rows.retain(|row| match row.action {
            Action::Deposit(_) | Action::Withdrawal(_) => used.insert(row.tx),
            _ => true,
        });
        let whole_file = accounts(&run(&rows));
        for client in 1..=3 {
            let own: Vec<_> = rows.iter().filter(|row| row.client == client).copied().collect();
            let alone = accounts(&run(&own));
            prop_assert_eq!(whole_file.get(&client), alone.get(&client), "client {}", client);
        }
    }
}

/// Guards the tests above. If the random files stopped reaching one of these results, the
/// properties could pass without ever testing it.
#[test]
fn the_random_files_reach_every_result() {
    let mut runner = TestRunner::deterministic();
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for _ in 0..CASES {
        let rows = files().new_tree(&mut runner).unwrap().current();
        for step in steps(&rows) {
            let action = match step.row.action {
                Action::Deposit(_) => "deposit",
                Action::Withdrawal(_) => "withdrawal",
                Action::Dispute => "dispute",
                Action::Resolve => "resolve",
                Action::Chargeback => "chargeback",
            };
            *seen
                .entry(format!("{action}: {:?}", step.result))
                .or_default() += 1;
        }
    }
    println!("{seen:#?}");
    for expected in [
        "deposit: Ok(Applied)",
        "deposit: Ok(Ignored(AccountLocked))",
        "deposit: Err(DuplicateTx)",
        "deposit: Err(Overflow)",
        "withdrawal: Ok(Applied)",
        "withdrawal: Ok(Ignored(AccountLocked))",
        "withdrawal: Ok(Ignored(NotEnoughFunds))",
        "withdrawal: Err(DuplicateTx)",
        "dispute: Ok(Applied)",
        "dispute: Ok(Ignored(UnknownTx))",
        "dispute: Ok(Ignored(WrongClient))",
        "dispute: Ok(Ignored(AlreadyDisputed))",
        "dispute: Ok(Ignored(ChargedBack))",
        "dispute: Ok(Ignored(AccountLocked))",
        "dispute: Err(Overflow)",
        "resolve: Ok(Applied)",
        "resolve: Ok(Ignored(NotDisputed))",
        "chargeback: Ok(Applied)",
        "chargeback: Ok(Ignored(NotDisputed))",
    ] {
        assert!(seen.contains_key(expected), "never reached {expected}");
    }
}

/// The same guard for I12: the random bytes must get past the header and into every bad row reason.
#[test]
fn the_random_bytes_reach_every_bad_row_reason() {
    let mut runner = TestRunner::deterministic();
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for _ in 0..CASES {
        let file = bytes().new_tree(&mut runner).unwrap().current();
        let (stdout, stderr, finished) = output(&file);
        for reason in reasons(&stderr) {
            *seen.entry(reason.to_string()).or_default() += 1;
        }
        let end = match (finished, stdout.lines().count()) {
            (false, _) => "fatal",
            (true, 0..=1) => "finished without accounts",
            (true, _) => "finished with accounts",
        };
        *seen.entry(end.to_string()).or_default() += 1;
    }
    println!("{seen:#?}");
    for expected in [
        BadRow::Unreadable,
        BadRow::ExtraFields,
        BadRow::UnknownType,
        BadRow::BadClient,
        BadRow::BadTx,
        BadRow::MissingAmount,
        BadRow::BadAmount,
        BadRow::TooManyDecimals,
        BadRow::ZeroAmount,
        BadRow::AmountTooLarge,
        BadRow::DuplicateTx,
        BadRow::Overflow,
    ] {
        let expected = expected.to_string();
        assert!(seen.contains_key(&expected), "never reached {expected}");
    }
    for expected in [
        "fatal",
        "finished without accounts",
        "finished with accounts",
    ] {
        assert!(seen.contains_key(expected), "never reached {expected}");
    }
}
