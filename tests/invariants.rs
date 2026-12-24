//! One property test per invariant in INVARIANTS.md.
//!
//! I12 and I13 need the parser and the output, so they aren't here yet. I4 only covers the bad
//! rows the engine finds, for the same reason.

use std::collections::{BTreeMap, BTreeSet};

use escrowd::account::Account;
use escrowd::engine::{Engine, Outcome, Reason};
use escrowd::error::BadRow;
use escrowd::money::Money;
use escrowd::transaction::{ClientId, Kind, Transaction, TxId};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;

use model::Model;

/// How many random files each test tries.
const CASES: u32 = 1_000;

/// The random rows never use this id.
const UNUSED_TX: TxId = 0;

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
        withdrawals: Vec<(u16, i64)>,
    }

    #[derive(Clone)]
    struct Deposit {
        client: u16,
        tx: u32,
        amount: i64,
        status: Status,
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
            let duplicate = self.deposits.iter().any(|d| d.tx == tx);
            let locked = self.has_chargeback(client);
            match action {
                Action::Deposit(amount) if !duplicate => {
                    self.clients.insert(client);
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
                Action::Withdrawal(amount) if !duplicate => {
                    self.clients.insert(client);
                    if !locked && self.available(client) >= i128::from(amount) {
                        self.withdrawals.push((client, amount));
                    }
                }
                Action::Deposit(_) | Action::Withdrawal(_) => {}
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
            let own = self
                .withdrawals
                .iter()
                .filter(|(owner, _)| *owner == client);
            own.map(|(_, amount)| i128::from(*amount)).sum()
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
///
/// Each id has a usual client: 1, 11 and 21 are client 1's, 2, 12 and 22 are client 2's, and so
/// on. Most rows stick to that, so disputes often hit a real deposit. The rest pick any client.
fn files() -> impl Strategy<Value = Vec<Row>> {
    let actions = prop_oneof![
        4 => amounts().prop_map(Action::Deposit),
        3 => amounts().prop_map(Action::Withdrawal),
        4 => Just(Action::Dispute),
        2 => Just(Action::Resolve),
        2 => Just(Action::Chargeback),
    ];
    let any_client = prop_oneof![5 => Just(None), 1 => (1..=3u16).prop_map(Some)];
    let row = (1..=3u16, 0..=2u32, any_client, actions).prop_map(|(usual, group, any, action)| {
        let client = any.unwrap_or(usual);
        let tx = group * 10 + u32::from(usual);
        Row { client, tx, action }
    });
    prop::collection::vec(row, 1..=80)
}

// Helpers

fn money(units: i64) -> Money {
    Money::parse_amount(&format!("{}.{:04}", units / 10_000, units % 10_000)).unwrap()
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
    fn i5_an_ignored_row_changes_nothing_but_can_add_an_empty_account(rows in files()) {
        for step in steps(&rows) {
            let Ok(Outcome::Ignored(reason)) = step.result else { continue };
            let mut expected = step.before;
            let is_new = !accounts(&expected).contains_key(&step.row.client);
            if is_new && reason == Reason::NotEnoughFunds {
                // Another failed withdrawal with a different id must leave the same state behind.
                let other = Row { tx: UNUSED_TX, action: Action::Withdrawal(1), ..step.row };
                prop_assert_eq!(apply(&mut expected, other), step.result);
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
        let text = format!("{}.{:04}", units / 10_000, units % 10_000);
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
