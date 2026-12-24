//! One client's balances.

use crate::error::BadRow;
use crate::money::Money;

/// The balances of one client. A new account is empty and unlocked.
///
/// This only does the math. The engine decides which rows apply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    available: Money,
    held: Money,
    // Always available + held. Safe to store because set_balances is the only writer.
    total: Money,
    locked: bool,
}

impl Account {
    /// Money the client can use. Below zero if disputed money was already spent.
    pub fn available(&self) -> Money {
        self.available
    }

    /// Money held by open disputes.
    pub fn held(&self) -> Money {
        self.held
    }

    /// Available plus held.
    pub fn total(&self) -> Money {
        self.total
    }

    /// True once a deposit was charged back.
    pub fn is_locked(&self) -> bool {
        self.locked
    }
}

// The engine will be the first to use these.
#[cfg_attr(not(test), expect(dead_code))]
impl Account {
    /// Adds new money.
    pub(crate) fn deposit(&mut self, amount: Money) -> Result<(), BadRow> {
        self.set_balances(self.available.checked_add(amount)?, self.held)
    }

    /// Takes money out. The engine checks first that there is enough.
    pub(crate) fn withdraw(&mut self, amount: Money) -> Result<(), BadRow> {
        self.set_balances(self.available.checked_sub(amount)?, self.held)
    }

    /// Opens a dispute: moves money from available to held.
    pub(crate) fn hold(&mut self, amount: Money) -> Result<(), BadRow> {
        let available = self.available.checked_sub(amount)?;
        self.set_balances(available, self.held.checked_add(amount)?)
    }

    /// Resolves a dispute: moves held money back to available.
    pub(crate) fn release(&mut self, amount: Money) -> Result<(), BadRow> {
        let available = self.available.checked_add(amount)?;
        self.set_balances(available, self.held.checked_sub(amount)?)
    }

    /// Charges a dispute back: held money leaves the account, and the account is locked.
    pub(crate) fn charge_back(&mut self, amount: Money) -> Result<(), BadRow> {
        self.set_balances(self.available, self.held.checked_sub(amount)?)?;
        self.locked = true;
        Ok(())
    }

    /// The only place that writes balances. Changes all three, or none if one would overflow.
    fn set_balances(&mut self, available: Money, held: Money) -> Result<(), BadRow> {
        let total = available.checked_add(held)?;
        self.available = available;
        self.held = held;
        self.total = total;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: &str = "922337203685477.5807";

    fn money(text: &str) -> Money {
        Money::parse_amount(text).unwrap()
    }

    /// An account with this much deposited.
    fn account_with(amount: &str) -> Account {
        let mut account = Account::default();
        account.deposit(money(amount)).unwrap();
        account
    }

    /// An account where the whole i64 range was deposited, spent and then disputed.
    fn spent_and_disputed_to_the_limit() -> Account {
        let mut account = account_with(MAX);
        account.withdraw(money(MAX)).unwrap();
        account.hold(money(MAX)).unwrap();
        assert_balances(&account, &format!("-{MAX}"), MAX, "0.0000");
        account
    }

    fn assert_balances(account: &Account, available: &str, held: &str, total: &str) {
        let actual = [account.available(), account.held(), account.total()];
        assert_eq!(actual.map(|m| m.to_string()), [available, held, total]);
    }

    fn assert_overflow_changes_nothing(
        account: &mut Account,
        change: fn(&mut Account, Money) -> Result<(), BadRow>,
        amount: &str,
    ) {
        let before = account.clone();
        assert_eq!(change(account, money(amount)), Err(BadRow::Overflow));
        assert_eq!(*account, before);
    }

    #[test]
    fn a_new_account_is_empty_and_unlocked() {
        let account = Account::default();
        assert_balances(&account, "0.0000", "0.0000", "0.0000");
        assert!(!account.is_locked());
    }

    #[test]
    fn t1_deposit_adds_to_available_and_total() {
        let mut account = account_with("12.5");
        account.deposit(money("0.25")).unwrap();
        assert_balances(&account, "12.7500", "0.0000", "12.7500");
    }

    #[test]
    fn t2_withdraw_takes_from_available_and_total() {
        let mut account = account_with("12.5");
        account.withdraw(money("4")).unwrap();
        assert_balances(&account, "8.5000", "0.0000", "8.5000");
    }

    #[test]
    fn d1_hold_moves_available_to_held() {
        let mut account = account_with("12.5");
        account.hold(money("4")).unwrap();
        assert_balances(&account, "8.5000", "4.0000", "12.5000");
        assert!(!account.is_locked());
    }

    #[test]
    fn d2_spent_money_can_be_held_and_charged_back() {
        let mut account = account_with("10");
        account.withdraw(money("8")).unwrap();
        account.hold(money("10")).unwrap();
        assert_balances(&account, "-8.0000", "10.0000", "2.0000");
        account.charge_back(money("10")).unwrap();
        assert_balances(&account, "-8.0000", "0.0000", "-8.0000");
    }

    #[test]
    fn d8_release_moves_held_back_to_available() {
        let mut account = account_with("12.5");
        account.hold(money("4")).unwrap();
        account.release(money("4")).unwrap();
        assert_balances(&account, "12.5000", "0.0000", "12.5000");
        assert!(!account.is_locked());
    }

    #[test]
    fn d9_charge_back_takes_held_and_locks() {
        let mut account = account_with("12.5");
        account.hold(money("4")).unwrap();
        account.charge_back(money("4")).unwrap();
        assert_balances(&account, "8.5000", "0.0000", "8.5000");
        assert!(account.is_locked());
    }

    #[test]
    fn l2_open_disputes_can_still_close_on_a_locked_account() {
        let mut account = account_with("12.5");
        for amount in ["1", "2", "4"] {
            account.hold(money(amount)).unwrap();
        }
        account.charge_back(money("1")).unwrap();
        account.release(money("2")).unwrap();
        assert_balances(&account, "7.5000", "4.0000", "11.5000");
        assert!(account.is_locked());
        account.charge_back(money("4")).unwrap();
        assert_balances(&account, "7.5000", "0.0000", "7.5000");
        assert!(account.is_locked());
    }

    #[test]
    fn m9_deposit_checks_available_and_total() {
        let mut account = account_with(MAX);
        assert_overflow_changes_nothing(&mut account, Account::deposit, "0.0001");

        // Available is zero here, so only the total is too large.
        account.hold(money(MAX)).unwrap();
        assert_balances(&account, "0.0000", MAX, MAX);
        assert_overflow_changes_nothing(&mut account, Account::deposit, "0.0001");
    }

    #[test]
    fn m9_hold_checks_available_and_held() {
        // Available would go below the lowest i64.
        let mut account = spent_and_disputed_to_the_limit();
        assert_overflow_changes_nothing(&mut account, Account::hold, "0.0002");

        // Available has room again, so only held is too large.
        account.deposit(money(MAX)).unwrap();
        assert_balances(&account, "0.0000", MAX, MAX);
        assert_overflow_changes_nothing(&mut account, Account::hold, "0.0001");
    }

    #[test]
    fn m9_disputes_can_close_at_the_limit() {
        let mut resolved = spent_and_disputed_to_the_limit();
        resolved.release(money(MAX)).unwrap();
        assert_balances(&resolved, "0.0000", "0.0000", "0.0000");

        let mut charged_back = spent_and_disputed_to_the_limit();
        charged_back.charge_back(money(MAX)).unwrap();
        assert_balances(
            &charged_back,
            &format!("-{MAX}"),
            "0.0000",
            &format!("-{MAX}"),
        );
    }
}
