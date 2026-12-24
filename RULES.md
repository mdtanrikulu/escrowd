# Rules

How escrowd behaves. If a case isn't here, it hasn't been decided yet.

Every rule has one tag:

- **spec**: the spec says it
- **guard**: the spec promises it won't happen, but we handle it anyway
- **mine**: my call

Two words used below:

- **bad row**: skipped whole. No balance changes, no account is created, its tx id isn't used, and the run goes on.
- **ignored**: the row is valid but changes no balance. Not an error.

## Reading the file

- **C1** (mine): The first line that isn't blank (see C7) must be a header with exactly `type`, `client`, `tx` and `amount`, in any order. Columns are read by name. Any other header is fatal.
- **C2** (spec): Spaces around a value don't matter, in the header or in a row. That means everything Unicode counts as whitespace, so also tabs, non-breaking spaces and wide spaces. The exceptions are `\n` and `\r`, because they end the row (C8).
- **C3** (mine): Fields missing from the end of a row count as blank, so `dispute,1,1` is fine. Extra fields make it a bad row.
- **C4** (mine): The types are `deposit`, `withdrawal`, `dispute`, `resolve` and `chargeback`, lowercase only. Anything else is a bad row.
- **C5** (guard): `client` and `tx` must be plain digits that fit a u16 and a u32. Otherwise it's a bad row. Leading zeros are fine, so client `007` is client 7. Clients and tx ids can come in any order (spec).
- **C6** (mine): A row with broken text encoding is a bad row, not a read error. That includes a broken amount on a dispute, even though M7 says we don't read it.
- **C7** (mine): Blank lines are skipped silently and don't count as bad rows. Only a truly empty line is blank. A line of only spaces is a bad row, or a bad header if it comes first.
- **C8** (mine): A row ends at `\n`, `\r\n` or a lone `\r`, same as in the `csv` crate. So Windows and old Mac line endings are fine, but a stray `\r` in the middle of a row splits it, and both halves are read as rows. A byte-order mark at the start of the file is fine too. But if it arrives split over two reads, it's a bad header. That can happen with a pipe, not with a normal file.
- **C9** (mine): Quotes aren't special. A quote is just a character, so `"deposit"` in quotes is a bad row, and an unclosed quote can't swallow the rows after it.
- **C10** (mine): A row with several problems gets one reason, the first in this order: unreadable, too many fields, type, amount, client, tx, duplicate id, overflow.
- **C11** (mine): A file cut off in the middle of a row can't be told from a complete one. The last line doesn't need a newline, so what's left of it is read like any other row. If `500.00` was cut to `50`, we deposit 50.

## Money

- **M1** (mine): Money is a whole number of ten-thousandths. Never a float.
- **M2** (spec): Amounts can have zero to four decimals: `7`, `7.0` and `7.2500` all work.
- **M3** (guard): More than four decimals is a bad row, even `1.00000`. We never round.
- **M4** (mine): An amount is digits, optionally followed by a point and more digits. Leading zeros are fine, so `007.5` is 7.5. `+1`, `.5`, `1.` and `1e3` are bad rows.
- **M5** (mine): Zero and negative amounts are bad rows.
- **M6** (guard): A deposit or withdrawal with no amount is a bad row.
- **M7** (guard): The amount on a dispute, resolve or chargeback isn't read, whatever it says. The row still applies.
- **M8** (mine): There is no limit of our own. An amount that doesn't fit an i64 is a bad row.
- **M9** (mine): A row that would overflow available, held or total is a bad row.

## Accounts

- **A1** (spec): Every valid row creates the account of the client it names. That includes rows that are then ignored, like a failed withdrawal or a dispute on an unknown tx. A bad row creates nothing.
- **A2** (spec): Total is always available plus held.

## Deposits and withdrawals

- **T1** (spec): A deposit adds to available and total.
- **T2** (spec): A withdrawal takes from available and total. If available is too low it fails and is ignored.
- **T3** (guard): A deposit or withdrawal that reuses a remembered tx id is a bad row. This is checked first, so it's a bad row on a locked account too.
- **T4** (mine): The ids of all deposits and withdrawals that went through are remembered. Bad and ignored rows aren't, failed withdrawals included, so their id can still be used later.

## Disputes

- **D1** (spec): A dispute moves the full deposit from available to held. Total stays the same.
- **D2** (mine): That holds even if the money is already spent. Available can go below zero, and a chargeback can leave total below zero. The client owes us.
- **D3** (mine): Only deposits can be disputed. A dispute on a withdrawal is ignored.
- **D4** (spec): A dispute, resolve or chargeback on an unknown tx is ignored.
- **D5** (spec): A dispute that comes before its deposit is dropped for good. It isn't applied later.
- **D6** (mine): A dispute, resolve or chargeback from a client who doesn't own the deposit is ignored.
- **D7** (mine): A second dispute is ignored while one is open. After a resolve, the deposit can be disputed again.
- **D8** (spec): A resolve moves the deposit back from held to available. Total stays the same.
- **D9** (spec): A chargeback takes the deposit out of held and total, and locks the account.
- **D10** (spec): A resolve or chargeback with no open dispute is ignored. That includes a chargeback after a resolve.
- **D11** (spec): A chargeback is final. That deposit can't be disputed again.

## Locked accounts

- **L1** (mine): A locked account ignores deposits, withdrawals and new disputes.
- **L2** (mine): A dispute that was open before the lock can still be resolved or charged back, so money never gets stuck in held. The account stays locked.
- **L3** (mine): A locked account is never unlocked.

## Output

- **O1** (spec): Stdout is only the result: the header `client,available,held,total,locked`, then one row per account, locked ones included.
- **O2** (mine): Amounts always have four decimals. Negative ones start with a minus, like `-0.5000`. The spec says the way round values are shown doesn't matter, and its two sample outputs print the same numbers differently, so there is nothing for "examples win" to settle. Four fixed places matches the required precision and is less code.
- **O3** (mine): An empty file, or one with only a header, prints just the output header and exits 0. A file with only blank lines counts as empty. The empty file is the one exception to C1.
- **O4** (mine): Rows are sorted by client id, so two runs on the same file print the same thing.

## Errors and exit codes

- **E1** (mine): These are fatal: anything other than one argument, a file that can't be opened, a bad header, a read error, or output that can't be written, like on a full disk. A fatal error prints one line on stderr saying why, no summary, and exits non-zero.
- **E2** (mine): A read error halfway prints nothing on stdout.
- **E3** (mine): A run that finishes exits 0, even if rows were skipped.
- **E4** (mine): Each bad row gets one line on stderr with its row number and the reason. We use the number `csv` gives us: data rows count from 1, blank lines aren't counted. If there was at least one, a summary count comes last. Ignored rows get no line, so a clean run prints nothing on stderr.
- **E5** (mine): If stdout is closed early, like when piping into `head`, we stop with no message and exit 0. This is not an E1 error.
- **E6** (mine): If stderr can't be written, we carry on. The result matters more than the messages.
- **E7** (mine): Running out of memory kills the run, with nothing on stdout. We set no limit on the number of deposits or the length of a line, so a big enough file can do this. A line with millions of commas costs far more memory than its size, because `csv` stores a position for every field. The message and the exit code come from Rust or the system, not from us.
- **E8** (mine): If stdout isn't open for writing, the accounts are lost and the run still exits 0. Rust hides that error, so we never see it and can't treat it as E1. The summary still prints.
