//! What a valid row says.

use crate::money::Money;

/// Identifies a client.
pub type ClientId = u16;

/// Identifies a deposit or withdrawal.
pub type TxId = u32;

/// One valid row of the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transaction {
    /// The client the row names.
    pub client: ClientId,
    /// The row's own id, or the id of the deposit a dispute, resolve or chargeback is about.
    pub tx: TxId,
    /// What the row asks for.
    pub kind: Kind,
}

/// What a row asks for. Only deposits and withdrawals carry an amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Put money in.
    Deposit(Money),
    /// Take money out.
    Withdrawal(Money),
    /// Question a deposit and hold its money.
    Dispute,
    /// End a dispute and give the money back to the client.
    Resolve,
    /// End a dispute by reversing the deposit.
    Chargeback,
}
