//! All accounts, and the rules for changing them.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::account::Account;
use crate::error::BadRow;
use crate::money::Money;
use crate::transaction::{ClientId, Kind, Transaction, TxId};

/// What happened to a valid row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The row changed an account.
    Applied,
    /// The row changed no balance.
    Ignored(Reason),
}

/// Why a valid row was ignored. That's normal and gets no message.
///
/// A row that can't be accepted at all is a [`BadRow`] instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The withdrawal is larger than what's available.
    NotEnoughFunds,
    /// The account is locked.
    AccountLocked,
    /// No remembered deposit has this id. It may be a withdrawal's, which can't be disputed.
    UnknownTx,
    /// The deposit belongs to another client.
    WrongClient,
    /// The deposit already has an open dispute.
    AlreadyDisputed,
    /// The deposit was charged back, which is final.
    ChargedBack,
    /// The deposit has no open dispute to end.
    NotDisputed,
}

/// Every account, and every deposit and withdrawal that went through.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Engine {
    accounts: BTreeMap<ClientId, Account>,
    deposits: HashMap<TxId, Deposit>,
    // Only the ids, to notice a reused one. A withdrawal can't be disputed.
    withdrawals: HashSet<TxId>,
}

/// A deposit that went through, kept because it can be disputed at any time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Deposit {
    client: ClientId,
    amount: Money,
    state: DepositState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DepositState {
    Normal,
    Disputed,
    ChargedBack,
}

impl Engine {
    /// An engine with no accounts.
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies one row. A bad row changes nothing.
    pub fn apply(&mut self, transaction: Transaction) -> Result<Outcome, BadRow> {
        let Transaction { client, tx, kind } = transaction;
        match kind {
            Kind::Deposit(amount) => self.deposit(client, tx, amount),
            Kind::Withdrawal(amount) => self.withdraw(client, tx, amount),
            Kind::Dispute => self.dispute(client, tx),
            Kind::Resolve => self.resolve(client, tx),
            Kind::Chargeback => self.charge_back(client, tx),
        }
    }

    /// Every account, sorted by client id.
    pub fn accounts(&self) -> impl Iterator<Item = (ClientId, &Account)> {
        self.accounts
            .iter()
            .map(|(client, account)| (*client, account))
    }

    fn deposit(&mut self, client: ClientId, tx: TxId, amount: Money) -> Result<Outcome, BadRow> {
        self.reject_duplicate(tx)?;
        let account = self.accounts.entry(client).or_default();
        if account.is_locked() {
            return Ok(Outcome::Ignored(Reason::AccountLocked));
        }
        // A bad row mustn't leave a new account behind (A1). It can't, because a new account is
        // empty, so only an account that was already there can overflow.
        account.deposit(amount)?;
        let state = DepositState::Normal;
        self.deposits.insert(
            tx,
            Deposit {
                client,
                amount,
                state,
            },
        );
        Ok(Outcome::Applied)
    }

    fn withdraw(&mut self, client: ClientId, tx: TxId, amount: Money) -> Result<Outcome, BadRow> {
        self.reject_duplicate(tx)?;
        // Before the checks on purpose, because a failed withdrawal creates the account too (A1).
        let account = self.accounts.entry(client).or_default();
        if account.is_locked() {
            return Ok(Outcome::Ignored(Reason::AccountLocked));
        }
        if account.available() < amount {
            return Ok(Outcome::Ignored(Reason::NotEnoughFunds));
        }
        account.withdraw(amount)?;
        self.withdrawals.insert(tx);
        Ok(Outcome::Applied)
    }

    fn dispute(&mut self, client: ClientId, tx: TxId) -> Result<Outcome, BadRow> {
        let (deposit, account) = match self.find_deposit(client, tx) {
            Ok(found) => found,
            // The row is valid, so being ignored isn't an error.
            Err(reason) => return Ok(Outcome::Ignored(reason)),
        };
        // Before the lock on purpose, so a charged back deposit gives ChargedBack (D11).
        match deposit.state {
            DepositState::Normal => {}
            DepositState::Disputed => return Ok(Outcome::Ignored(Reason::AlreadyDisputed)),
            DepositState::ChargedBack => return Ok(Outcome::Ignored(Reason::ChargedBack)),
        }
        if account.is_locked() {
            return Ok(Outcome::Ignored(Reason::AccountLocked));
        }
        account.hold(deposit.amount)?;
        deposit.state = DepositState::Disputed;
        Ok(Outcome::Applied)
    }

    fn resolve(&mut self, client: ClientId, tx: TxId) -> Result<Outcome, BadRow> {
        let (deposit, account) = match self.find_disputed_deposit(client, tx) {
            Ok(found) => found,
            // The row is valid, so being ignored isn't an error.
            Err(reason) => return Ok(Outcome::Ignored(reason)),
        };
        account.release(deposit.amount)?;
        deposit.state = DepositState::Normal;
        Ok(Outcome::Applied)
    }

    fn charge_back(&mut self, client: ClientId, tx: TxId) -> Result<Outcome, BadRow> {
        let (deposit, account) = match self.find_disputed_deposit(client, tx) {
            Ok(found) => found,
            // The row is valid, so being ignored isn't an error.
            Err(reason) => return Ok(Outcome::Ignored(reason)),
        };
        account.charge_back(deposit.amount)?;
        deposit.state = DepositState::ChargedBack;
        Ok(Outcome::Applied)
    }

    fn reject_duplicate(&self, tx: TxId) -> Result<(), BadRow> {
        if self.deposits.contains_key(&tx) || self.withdrawals.contains(&tx) {
            return Err(BadRow::DuplicateTx);
        }
        Ok(())
    }

    /// Finds a deposit and its account, if the deposit belongs to this client. If not, returns why
    /// the row is ignored.
    fn find_deposit(
        &mut self,
        client: ClientId,
        tx: TxId,
    ) -> Result<(&mut Deposit, &mut Account), Reason> {
        // Before the checks on purpose, because an ignored row creates the account too (A1). A
        // dispute can still be a bad row, but only after its deposit created the account.
        let account = self.accounts.entry(client).or_default();
        let deposit = self.deposits.get_mut(&tx).ok_or(Reason::UnknownTx)?;
        if deposit.client != client {
            return Err(Reason::WrongClient);
        }
        Ok((deposit, account))
    }

    /// Same, but only if the deposit has an open dispute.
    fn find_disputed_deposit(
        &mut self,
        client: ClientId,
        tx: TxId,
    ) -> Result<(&mut Deposit, &mut Account), Reason> {
        let (deposit, account) = self.find_deposit(client, tx)?;
        if deposit.state != DepositState::Disputed {
            return Err(Reason::NotDisputed);
        }
        Ok((deposit, account))
    }
}

#[cfg(test)]
mod tests {
    use super::DepositState::{ChargedBack, Disputed, Normal};
    use super::*;

    const MAX: &str = "922337203685477.5807";

    // The three deposits of client 4 in locked_engine().
    const CHARGED_BACK_TX: TxId = 1;
    const NORMAL_TX: TxId = 2;
    const DISPUTED_TX: TxId = 3;

    fn deposit(client: ClientId, tx: TxId, amount: &str) -> Transaction {
        let kind = Kind::Deposit(Money::parse_amount(amount).unwrap());
        Transaction { client, tx, kind }
    }

    fn withdrawal(client: ClientId, tx: TxId, amount: &str) -> Transaction {
        let kind = Kind::Withdrawal(Money::parse_amount(amount).unwrap());
        Transaction { client, tx, kind }
    }

    fn dispute(client: ClientId, tx: TxId) -> Transaction {
        Transaction {
            client,
            tx,
            kind: Kind::Dispute,
        }
    }

    fn resolve(client: ClientId, tx: TxId) -> Transaction {
        Transaction {
            client,
            tx,
            kind: Kind::Resolve,
        }
    }

    fn chargeback(client: ClientId, tx: TxId) -> Transaction {
        Transaction {
            client,
            tx,
            kind: Kind::Chargeback,
        }
    }

    /// Applies rows that must all go through.
    fn apply_all(engine: &mut Engine, rows: &[Transaction]) {
        for row in rows {
            assert_eq!(engine.apply(*row), Ok(Outcome::Applied), "{row:?}");
        }
    }

    /// A new engine after rows that must all go through.
    fn engine_with(rows: &[Transaction]) -> Engine {
        let mut engine = Engine::new();
        apply_all(&mut engine, rows);
        engine
    }

    /// The row is ignored for this reason, and its client has an account (A1). Everything else is
    /// the same as before: every balance, lock and deposit state, and nothing new is remembered.
    fn assert_ignored(engine: &mut Engine, row: Transaction, reason: Reason) {
        let mut expected = engine.clone();
        expected.accounts.entry(row.client).or_default();
        assert_eq!(engine.apply(row), Ok(Outcome::Ignored(reason)), "{row:?}");
        assert_eq!(*engine, expected, "{row:?}");
    }

    /// The row is bad for this reason, and the whole engine is the same as before.
    fn assert_bad(engine: &mut Engine, row: Transaction, reason: BadRow) {
        let before = engine.clone();
        assert_eq!(engine.apply(row), Err(reason), "{row:?}");
        assert_eq!(*engine, before, "{row:?}");
    }

    /// Checks every account: client, available, held, total, locked.
    fn assert_accounts(engine: &Engine, expected: &[(ClientId, &str, &str, &str, bool)]) {
        let actual: Vec<_> = engine
            .accounts()
            .map(|(client, account)| {
                let [available, held, total] =
                    [account.available(), account.held(), account.total()].map(|m| m.to_string());
                (client, available, held, total, account.is_locked())
            })
            .collect();
        let expected: Vec<_> = expected
            .iter()
            .map(|&(client, available, held, total, locked)| {
                (client, available.into(), held.into(), total.into(), locked)
            })
            .collect();
        assert_eq!(actual, expected);
    }

    /// Checks every remembered deposit: its id and state.
    fn assert_deposits(engine: &Engine, expected: &[(TxId, DepositState)]) {
        let mut actual: Vec<_> = engine
            .deposits
            .iter()
            .map(|(tx, d)| (*tx, d.state))
            .collect();
        actual.sort_by_key(|(tx, _)| *tx);
        assert_eq!(actual, expected);
    }

    // Rules

    #[test]
    fn a1_every_valid_row_creates_the_account() {
        let mut engine = engine_with(&[deposit(4, 1, "3")]);
        assert_ignored(&mut engine, withdrawal(5, 2, "1"), Reason::NotEnoughFunds);
        // An unknown id, and a deposit of another client.
        assert_ignored(&mut engine, dispute(6, 9), Reason::UnknownTx);
        assert_ignored(&mut engine, resolve(7, 9), Reason::UnknownTx);
        assert_ignored(&mut engine, chargeback(8, 1), Reason::WrongClient);
        let empty = |client| (client, "0.0000", "0.0000", "0.0000", false);
        assert_accounts(
            &engine,
            &[
                (4, "3.0000", "0.0000", "3.0000", false),
                empty(5),
                empty(6),
                empty(7),
                empty(8),
            ],
        );
    }

    #[test]
    fn a1_a_bad_row_creates_nothing() {
        let mut engine = engine_with(&[deposit(4, 1, "3")]);
        assert_bad(&mut engine, deposit(9, 1, "5"), BadRow::DuplicateTx);
        assert_bad(&mut engine, withdrawal(9, 1, "5"), BadRow::DuplicateTx);
        assert_accounts(&engine, &[(4, "3.0000", "0.0000", "3.0000", false)]);
    }

    #[test]
    fn t1_a_deposit_adds_money_and_is_remembered() {
        let engine = engine_with(&[deposit(4, 1, "3"), deposit(4, 2, "0.5")]);
        assert_accounts(&engine, &[(4, "3.5000", "0.0000", "3.5000", false)]);
        assert_deposits(&engine, &[(1, Normal), (2, Normal)]);
    }

    #[test]
    fn t2_a_withdrawal_can_take_everything_available() {
        let engine = engine_with(&[deposit(4, 1, "3"), withdrawal(4, 2, "3")]);
        assert_accounts(&engine, &[(4, "0.0000", "0.0000", "0.0000", false)]);
    }

    #[test]
    fn t3_reusing_a_remembered_id_is_a_bad_row() {
        // 1 is a deposit and 2 is a withdrawal.
        let mut engine = engine_with(&[
            deposit(4, 1, "3"),
            withdrawal(4, 2, "1"),
            deposit(5, 3, "3"),
        ]);
        for tx in [1, 2] {
            for client in [4, 5] {
                assert_bad(&mut engine, deposit(client, tx, "1"), BadRow::DuplicateTx);
                assert_bad(
                    &mut engine,
                    withdrawal(client, tx, "1"),
                    BadRow::DuplicateTx,
                );
            }
        }
    }

    #[test]
    fn t4_a_failed_withdrawal_isnt_remembered() {
        let mut engine = engine_with(&[deposit(4, 1, "3")]);
        assert_ignored(&mut engine, withdrawal(4, 2, "50"), Reason::NotEnoughFunds);
        apply_all(&mut engine, &[deposit(4, 3, "50"), withdrawal(4, 2, "50")]);
        assert_accounts(&engine, &[(4, "3.0000", "0.0000", "3.0000", false)]);
    }

    #[test]
    fn d1_a_dispute_holds_the_full_deposit() {
        let engine = engine_with(&[deposit(4, 1, "3"), deposit(4, 2, "5"), dispute(4, 1)]);
        assert_accounts(&engine, &[(4, "5.0000", "3.0000", "8.0000", false)]);
        assert_deposits(&engine, &[(1, Disputed), (2, Normal)]);
    }

    #[test]
    fn d2_spent_money_can_be_disputed_and_charged_back() {
        let mut engine = engine_with(&[deposit(4, 1, "10"), withdrawal(4, 2, "8"), dispute(4, 1)]);
        assert_accounts(&engine, &[(4, "-8.0000", "10.0000", "2.0000", false)]);
        apply_all(&mut engine, &[chargeback(4, 1)]);
        assert_accounts(&engine, &[(4, "-8.0000", "0.0000", "-8.0000", true)]);
    }

    #[test]
    fn d3_a_withdrawal_cant_be_disputed() {
        let mut engine = engine_with(&[deposit(4, 1, "3"), withdrawal(4, 2, "1")]);
        assert_ignored(&mut engine, dispute(4, 2), Reason::UnknownTx);
    }

    #[test]
    fn d5_a_dispute_before_its_deposit_is_dropped_for_good() {
        let mut engine = engine_with(&[deposit(4, 1, "3")]);
        assert_ignored(&mut engine, dispute(4, 2), Reason::UnknownTx);
        apply_all(&mut engine, &[deposit(4, 2, "5")]);
        assert_accounts(&engine, &[(4, "8.0000", "0.0000", "8.0000", false)]);
        assert_deposits(&engine, &[(1, Normal), (2, Normal)]);
    }

    #[test]
    fn d7_a_resolved_deposit_can_be_disputed_again() {
        let engine = engine_with(&[
            deposit(4, 1, "3"),
            dispute(4, 1),
            resolve(4, 1),
            dispute(4, 1),
        ]);
        assert_accounts(&engine, &[(4, "0.0000", "3.0000", "3.0000", false)]);
        assert_deposits(&engine, &[(1, Disputed)]);
    }

    #[test]
    fn d8_a_resolve_gives_the_money_back() {
        let engine = engine_with(&[
            deposit(4, 1, "3"),
            deposit(4, 2, "5"),
            dispute(4, 1),
            resolve(4, 1),
        ]);
        assert_accounts(&engine, &[(4, "8.0000", "0.0000", "8.0000", false)]);
        assert_deposits(&engine, &[(1, Normal), (2, Normal)]);
    }

    #[test]
    fn d9_a_chargeback_removes_the_money_and_locks_only_that_account() {
        let engine = engine_with(&[
            deposit(4, 1, "3"),
            deposit(4, 2, "5"),
            deposit(6, 3, "7"),
            dispute(4, 1),
            chargeback(4, 1),
        ]);
        assert_accounts(
            &engine,
            &[
                (4, "5.0000", "0.0000", "5.0000", true),
                (6, "7.0000", "0.0000", "7.0000", false),
            ],
        );
        assert_deposits(&engine, &[(1, ChargedBack), (2, Normal), (3, Normal)]);
    }

    #[test]
    fn l2_open_disputes_can_still_end_on_a_locked_account() {
        let mut engine = engine_with(&[
            deposit(4, 1, "1"),
            deposit(4, 2, "2"),
            deposit(4, 3, "4"),
            dispute(4, 1),
            dispute(4, 2),
            dispute(4, 3),
            chargeback(4, 1),
        ]);
        assert_accounts(&engine, &[(4, "0.0000", "6.0000", "6.0000", true)]);
        apply_all(&mut engine, &[resolve(4, 2)]);
        assert_accounts(&engine, &[(4, "2.0000", "4.0000", "6.0000", true)]);
        apply_all(&mut engine, &[chargeback(4, 3)]);
        assert_accounts(&engine, &[(4, "2.0000", "0.0000", "2.0000", true)]);
        assert_deposits(&engine, &[(1, ChargedBack), (2, Normal), (3, ChargedBack)]);
    }

    #[test]
    fn l3_a_resolve_doesnt_unlock_the_account() {
        let mut engine = locked_engine();
        apply_all(&mut engine, &[resolve(4, DISPUTED_TX)]);
        assert_accounts(&engine, &[(4, "7.0000", "0.0000", "7.0000", true)]);
        assert_ignored(&mut engine, deposit(4, 9, "1"), Reason::AccountLocked);
    }

    #[test]
    fn m9_a_deposit_that_overflows_is_a_bad_row_and_isnt_remembered() {
        let mut engine = engine_with(&[deposit(4, 1, MAX)]);
        assert_bad(&mut engine, deposit(4, 2, "0.0001"), BadRow::Overflow);
        assert_deposits(&engine, &[(1, Normal)]);
    }

    #[test]
    fn m9_a_dispute_that_overflows_is_a_bad_row_and_doesnt_open() {
        let mut engine = engine_with(&[
            deposit(4, 1, MAX),
            withdrawal(4, 2, MAX),
            deposit(4, 3, MAX),
            withdrawal(4, 4, MAX),
            dispute(4, 1),
        ]);
        assert_bad(&mut engine, dispute(4, 3), BadRow::Overflow);
        assert_deposits(&engine, &[(1, Disputed), (3, Normal)]);
    }

    #[test]
    fn o4_accounts_come_sorted_by_client() {
        let engine = engine_with(&[
            deposit(300, 1, "1"),
            deposit(2, 2, "1"),
            deposit(41, 3, "1"),
        ]);
        let clients: Vec<_> = engine.accounts().map(|(client, _)| client).collect();
        assert_eq!(clients, [2, 41, 300]);
    }

    // Ignore reasons

    /// Client 4 is locked, with one deposit charged back, one normal and one in dispute.
    fn locked_engine() -> Engine {
        let engine = engine_with(&[
            deposit(4, CHARGED_BACK_TX, "1"),
            deposit(4, NORMAL_TX, "2"),
            deposit(4, DISPUTED_TX, "5"),
            dispute(4, CHARGED_BACK_TX),
            dispute(4, DISPUTED_TX),
            chargeback(4, CHARGED_BACK_TX),
        ]);
        assert_accounts(&engine, &[(4, "2.0000", "5.0000", "7.0000", true)]);
        assert_deposits(
            &engine,
            &[
                (CHARGED_BACK_TX, ChargedBack),
                (NORMAL_TX, Normal),
                (DISPUTED_TX, Disputed),
            ],
        );
        engine
    }

    #[test]
    fn t2_not_enough_funds() {
        let mut engine = engine_with(&[deposit(4, 1, "3"), deposit(4, 2, "5"), dispute(4, 2)]);
        // Total is 8, but only 3 of it is available.
        assert_ignored(
            &mut engine,
            withdrawal(4, 3, "3.0001"),
            Reason::NotEnoughFunds,
        );
    }

    #[test]
    fn l1_account_locked() {
        let mut engine = locked_engine();
        for row in [
            deposit(4, 8, "1"),
            withdrawal(4, 9, "1"),
            dispute(4, NORMAL_TX),
        ] {
            assert_ignored(&mut engine, row, Reason::AccountLocked);
        }
        // The ignored rows weren't remembered, so another client can use their ids (T4).
        apply_all(&mut engine, &[deposit(5, 8, "1"), withdrawal(5, 9, "1")]);
    }

    #[test]
    fn d4_unknown_tx() {
        let mut engine = engine_with(&[deposit(4, 1, "3"), dispute(4, 1)]);
        for row in [dispute(4, 7), resolve(4, 7), chargeback(4, 7)] {
            assert_ignored(&mut engine, row, Reason::UnknownTx);
        }
    }

    #[test]
    fn d6_wrong_client() {
        let mut engine = engine_with(&[
            deposit(4, 1, "3"),
            deposit(4, 2, "3"),
            deposit(5, 3, "3"),
            dispute(4, 2),
        ]);
        for row in [dispute(5, 1), resolve(5, 2), chargeback(5, 2)] {
            assert_ignored(&mut engine, row, Reason::WrongClient);
        }
    }

    #[test]
    fn d7_already_disputed() {
        let mut engine = engine_with(&[deposit(4, 1, "3"), dispute(4, 1)]);
        assert_ignored(&mut engine, dispute(4, 1), Reason::AlreadyDisputed);
    }

    #[test]
    fn d10_not_disputed() {
        let mut engine = locked_engine();
        apply_all(&mut engine, &[resolve(4, DISPUTED_TX)]);
        // Charged back, never disputed, and just resolved.
        for tx in [CHARGED_BACK_TX, NORMAL_TX, DISPUTED_TX] {
            assert_ignored(&mut engine, resolve(4, tx), Reason::NotDisputed);
            assert_ignored(&mut engine, chargeback(4, tx), Reason::NotDisputed);
        }
    }

    #[test]
    fn d11_charged_back() {
        let mut engine = engine_with(&[deposit(4, 1, "3"), dispute(4, 1), chargeback(4, 1)]);
        assert_ignored(&mut engine, dispute(4, 1), Reason::ChargedBack);
    }

    // Check order

    #[test]
    fn order_duplicate_id_comes_before_the_lock() {
        let mut engine = locked_engine();
        for tx in [CHARGED_BACK_TX, NORMAL_TX, DISPUTED_TX] {
            assert_bad(&mut engine, deposit(4, tx, "1"), BadRow::DuplicateTx);
            assert_bad(&mut engine, withdrawal(4, tx, "1"), BadRow::DuplicateTx);
        }
    }

    #[test]
    fn order_duplicate_id_comes_before_funds() {
        let mut engine = engine_with(&[deposit(4, 1, "3")]);
        assert_bad(&mut engine, withdrawal(4, 1, "50"), BadRow::DuplicateTx);
    }

    #[test]
    fn order_duplicate_id_comes_before_overflow() {
        let mut engine = engine_with(&[deposit(4, 1, MAX)]);
        assert_bad(&mut engine, deposit(4, 1, MAX), BadRow::DuplicateTx);
    }

    #[test]
    fn order_the_lock_comes_before_funds() {
        assert_ignored(
            &mut locked_engine(),
            withdrawal(4, 9, "50"),
            Reason::AccountLocked,
        );
    }

    #[test]
    fn order_deposit_state_comes_before_the_lock() {
        let mut engine = locked_engine();
        assert_ignored(
            &mut engine,
            dispute(4, CHARGED_BACK_TX),
            Reason::ChargedBack,
        );
        assert_ignored(
            &mut engine,
            dispute(4, DISPUTED_TX),
            Reason::AlreadyDisputed,
        );
    }

    #[test]
    fn order_wrong_client_comes_before_deposit_state() {
        let mut engine = locked_engine();
        for tx in [CHARGED_BACK_TX, NORMAL_TX, DISPUTED_TX] {
            for row in [dispute(5, tx), resolve(5, tx), chargeback(5, tx)] {
                assert_ignored(&mut engine, row, Reason::WrongClient);
            }
        }
    }
}
