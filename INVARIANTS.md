# Invariants

These always hold, whatever is in the file. Each one gets a property test with its id in the name.

- **I1**: Total is always available plus held. (A2)
- **I2**: Held is exactly the sum of the client's deposits that are in dispute right now, so it's never below zero. (D1, D8, D9)
- **I3**: Total is exactly the client's accepted deposits, minus their successful withdrawals, minus their charged back deposits. (T1, T2, D9)
- **I4**: A bad row changes nothing. The output is the same as if the row weren't in the file. (all C and M bad rows, T3)
- **I5**: An ignored row changes no balance, no lock and no deposit state, and nothing new is remembered. A deposit ignored on a locked account isn't remembered either. At most, it creates an account with zeros for the client it names. (A1, T2, T4, L1, D3 to D7, D10, D11)
- **I6**: A row only ever changes the account of the client it names. (D6)
- **I7**: A withdrawal never takes available below zero. Only a dispute can. (T2, D2)
- **I8**: An account is locked exactly when at least one of its deposits was charged back. (D9, L3)
- **I9**: Once an account is locked, only a resolve or chargeback of a dispute that was already open changes its balances. (L1, L2)
- **I10**: An open dispute can always be closed. A resolve or chargeback from the right client always goes through, even on a locked account or near the i64 limit. (L2, M9)
- **I11**: Printing an amount and parsing it back gives the same amount. Every printed amount has exactly four decimals. (M1, M2, O2)
- **I12**: No input makes the program panic, whatever the bytes. (E1)
- **I13**: The same file always gives the same output, byte for byte, with each client once and sorted by id. (O4)
- **I14**: With unique tx ids, a client's result depends only on that client's own rows. Running the whole file or only that client's rows gives the same account. (T3, D6)
