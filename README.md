# escrowd

A small payments engine in Rust. It reads a CSV of transactions, applies them in order, and prints one line per client with their balances.

- [RULES.md](RULES.md): every behaviour, one id per rule (like `D9`)
- [INVARIANTS.md](INVARIANTS.md): what always holds, whatever is in the file (like `I3`)
- [AGENTS.md](AGENTS.md): the design, and how I worked with an AI agent

The ids in brackets below point to those files.

## Build, run, test

```
cargo build --release
cargo run --release -- transactions.csv > accounts.csv
cargo test
```

Built and tested with Rust 1.101 on Linux and Rust 1.95 on macOS. Two tests only run on Linux: the full disk and running out of memory.

There's an example in the repo:

```
$ cargo run -- tests/fixtures/readme_example/input.csv
row 8: unknown type
row 13: more than four decimals
client,available,held,total,locked
10,162.0956,0.0000,162.0956,false
20,0.0000,80.5000,80.5000,false
30,-35.0000,0.0000,-35.0000,true
40,7.0000,0.0000,7.0000,false
bad rows skipped: 2
```

The accounts go to stdout, everything else to stderr. Client 20 has an open dispute, so their money is held. Client 30 deposited 40, spent 35 of it, and then the deposit was charged back. They owe 35 and the account is locked.

## Design

```
file -> input.rs -> engine.rs -> lib.rs -> stdout
        rows        rules        output
```

| File | What it does |
|---|---|
| `main.rs` | The argument, opening the file, the exit code |
| `lib.rs` | `run()`: reads everything, then writes the accounts |
| `input.rs` | Checks the header and turns each row into a transaction or a bad row |
| `engine.rs` | All accounts and deposits. Decides what applies and what is ignored |
| `account.rs` | One client's balances. Only does the math |
| `money.rs` | Reading, printing and adding exact amounts |
| `transaction.rs`, `error.rs` | The types they share |

The choices that matter most:

- **Money is an `i64` counting ten-thousandths**, never a float (M1). All math on it is checked.
- **The engine doesn't know about CSV.** It takes a transaction and returns applied, ignored with a reason, or bad row.
- **Total is stored, but only one function writes balances.** It works out the total first, then changes all three numbers or none.
- **Deposits are remembered in full, withdrawals only by id.** Only deposits can be disputed (D3). The withdrawal ids are there to notice a reused one (T3, T4).
- **No accounts are printed until the whole file is read.** If reading fails halfway, stdout stays empty (E2).

### Two things about the `csv` crate

I use `csv` for the parsing, but two of its behaviours would have caused trouble. `tests/csv_crate.rs` shows both, and `Cargo.lock` keeps us on the version I tested (1.4.0).

Its line number can be wrong, but its row number is right. So bad rows are reported by row number (E4):

```
unix endings: real line 3, csv line 3, csv row 2
windows endings: real line 3, csv line 2, csv row 2
two blank lines: real line 5, csv line 3, csv row 2
```

One quote that's never closed swallows the rest of the file. So quotes are switched off and treated as normal characters (C9):

```
quoting true: 2 of 4 rows, amount in row 2 is "6\ndeposit,8,3,7\nwithdrawal,8,4,1\n"
quoting false: 4 of 4 rows, amount in row 2 is "\"6"
```

## Assumptions

RULES.md has all of them. Each rule is tagged as coming from the assignment, guarding against something it says won't happen, or my own call. These are the ones worth knowing:

- **Header:** it must be there, with exactly the four columns, in any order. Any wrong header stops the run, except a completely empty file, which prints just the output header (C1, O3).
- **Bad rows:** they're skipped and reported, and the run goes on. One broken row shouldn't cost everyone else their result (E3, E4).
- **Amounts:** zero, negative, or more than four decimals is a bad row. We never round (M3, M5). A deposit or withdrawal of nothing isn't a real transaction, and a bank would treat it as a mistake in the file: accepting it would open an account and remember a deposit of zero that could be disputed later, for nothing.
- **Output:** amounts always have four decimals, and rows are sorted by client (O2, O4).
- **Disputes are only for deposits.** Holding the money of a withdrawal makes no sense, because it already left (D3).
- **Only the owner can dispute a deposit.** The same goes for resolving it or charging it back (D6).
- **A resolved deposit can be disputed again.** A chargeback is final, and a chargeback after a resolve does nothing (D7, D10, D11).
- **Spent money can still be disputed.** Available can go below zero, and after a chargeback so can the total. The client then owes the money (D2).
- **A failed withdrawal changes no balance** and can't be disputed (T2, D3).
- **Every valid row creates its client's account,** even if the row is then ignored, like a dispute on an unknown transaction. The assignment asks for a new record when a client is missing and names no exceptions, so I follow it as written (A1).
- **A reused transaction id is a bad row,** once a deposit or withdrawal with that id went through. A row that failed or was skipped leaves its id free (T3, T4).
- **Quotes aren't special.** A file with quotes around its fields doesn't work (C9).

### Locked accounts

A chargeback locks the account for good. After that, deposits, withdrawals and new disputes are ignored (L1, L3).

Disputes that were already open can still be resolved or charged back (L2). The simpler choice is to ignore everything, but then that money would sit in held forever, and a second fraudulent deposit could never be reversed. A locked account protects the money. It shouldn't stop us from finishing a case that's already open.

## Correctness

Every rule has at least one test with its id in the name. Search for `D7`, ignoring case, and you find the rule and its tests.

| Tests | What they check |
|---|---|
| 63 fixtures | An input and the accounts it must give. The real program runs on each |
| 89 unit tests | Every rule about rows, money and accounts up close, and every reason a row is ignored or bad |
| 19 command line tests | Exit code, stdout and stderr of the real program: missing file, full disk, closed output |
| 15 property tests | Every invariant, on 1,000 random files or amounts each |
| 2 guards | The random files really reach every kind of result |
| 2 `csv` tests | The two behaviours above |

**Fixtures.** The expected files were worked out from the rules before the program ran on them. The one exception is the example above, which I checked by hand afterwards.

**Property tests.** The random files use few clients and ids, and some amounts near the limit, so rows keep running into each other. Held, total and locked are compared with a second, much simpler version of the rules that shares no code with the engine. Another test feeds random bytes through `run()`, to check that nothing makes it panic (I12).

**Types.** Some mistakes don't compile. A dispute can't carry an amount, and a `Money` can only come from a valid amount, zero, or checked math.

## Error handling

| What happened | What we do |
|---|---|
| **Fatal:** wrong arguments, no such file, bad header, read or write error | One line on stderr, exit 1 (E1) |
| **Bad row:** broken text, unknown type, bad amount, reused transaction id, a balance that doesn't fit | Skip the whole row, one line on stderr with its number and the reason, a count at the end (E4) |
| **Ignored row:** not enough money, unknown transaction, locked account | No balance changes and nothing is printed, because this is normal |

A run that finishes exits 0, even if rows were skipped (E3). If stdout is closed early, like with `head`, we stop quietly and exit 0 (E5). If stderr can't be written, we carry on, because the result matters more (E6).

## Safety

- **No unsafe in our own code.** The compiler enforces it with `forbid(unsafe_code)`. Some dependencies use unsafe inside, like `csv` and `memchr`.
- **No `unwrap`, `expect` or `panic` in `src/`** outside the tests, and no `as` casts.
- **An overflow is a bad row,** never a wrong balance (M9).
- **Messages never repeat text from the file,** so a file can't write its own lines into a log.
- **Two dependencies:** `csv` reads and writes the files, `serde` matches fields to columns by name. `proptest` is only for the tests. `cargo audit` found nothing on 2026-12-24.

## Efficiency

The file is read one row at a time and rows aren't kept. What stays in memory is one entry per client, at most 65,536, one per deposit, because any deposit can be disputed later, and the id of every withdrawal that went through.

The example program writes a big test file, the same one every time:

```
cargo run --release --example generate -- 10000000 > big.csv
```

| 10 million rows, 6.2 million of them deposits | |
|---|---|
| Time | about 4.4 seconds (the middle of 5 runs, which took 4.36 to 4.66) |
| Peak memory | 363 MB |

I measured this in a Linux container on my own machine.

Most of the memory is deposits. Each slot in their table takes 25 bytes, and the table doubles when it's 7/8 full. While it doubles, the old and the new one both exist, and that's where the peak comes from. The withdrawal ids are in a table that grows the same way, with 5 bytes per slot.

`csv` can trim spaces itself, but it copies every row to do it. Trimming the four fields ourselves took about a quarter off the time.

## In a concurrent server

This is only a design. None of it is built.

Now imagine thousands of connections sending rows at the same time.

- **Split the work by client.** As long as transaction ids are unique, a client's result depends only on their own rows. That's I14, and it has a property test. So each worker can own some of the clients, with its own engine and no locks.
- **Keep each client's rows in order.** A worker takes rows from a queue one by one. If one client can send over several connections, the rows need a sequence number, because arrival order means nothing then.
- **Limit the queues.** When a worker falls behind, its connections have to wait instead of filling the memory.
- **Don't trust the connection.** It needs a maximum line length, a timeout, and a limit on bad rows.
- **Store the rows before confirming them.** Today everything is in memory and gone after a crash. A server needs a log it can replay, and deposits in a database.
- **Catch repeats after a restart too.** Connections drop and senders try again, so the same row will arrive twice. The check for reused ids handles that, but only while the ids are in memory. And each worker only knows the ids of its own clients.

`run()` reads from anything that implements `Read`, so a connection would work, but it only prints at the end. A server would call the engine row by row instead.

## Limits, and what I'd do with more time

### Limits

- **A file that was cut off can look complete.** If the last amount was `500.00` and only `50` arrived, we deposit 50 and say nothing (C11). A row count or checksum from the sender would solve it.
- **Memory has no limit.** If every possible transaction id were a deposit, the table would need 215 GB, and 322 GB while it grows. Withdrawal ids can add about 5 GB to that. These numbers are calculated, not measured. If memory runs out the run is killed, with nothing on stdout (E7).
- **One long line is kept in memory too.** A 200 MB line without commas peaked at 271 MB. Commas cost far more, because `csv` stores a position for every field: a 34 MB line of nothing but commas peaked at 1.3 GB (E7).
- **Exit 0 doesn't mean every row was fine.** A file with only bad rows still exits 0, and so does a run whose output was closed early (E3, E5). A script should check stderr too.
- **If stdout isn't open for writing, the accounts are lost and we still exit 0.** Rust hides that error, so we never see it. A full disk is noticed (E1, E8).
- **A byte-order mark that arrives in two pieces is a header error.** That can happen with a pipe, not with a normal file (C8).

### With more time

- **Move deposits to disk** once there are too many. That's the only real fix for the worst case above.
- **Set a maximum line length,** so an endless line or millions of commas become an error.
- **Three speedups I tried and left out:**

| Idea | Effect | Why not |
|---|---|---|
| Read amounts without building a text first | 11% less time | It's the code I least want to be clever |
| Link-time optimisation | about 5% less time | Slower builds for everyone |
| Pack each deposit tighter | 322 MB down to 222 MB | The worst case still doesn't fit, and it needs an unusual attribute |

I measured these on an earlier version, before the trimming change and before withdrawal ids were remembered. The times are from 2 million rows.

## How I used AI

I used Claude Code, an AI coding agent. It wrote most of the code and the tests. The decisions are mine.

- **Rules first.** The agent listed everything the assignment leaves open, and I decided each point. That became RULES.md, before there was any code.
- **Then the design.** It proposed one, I changed it, and only then did it start building.
- **Small steps, tests first.** One module at a time. It showed me the output and waited for my answer before the next step.
- **Expected results come from the rules.** The agent worked out the fixtures from RULES.md. I checked the example at the top by hand.
- **It made mistakes.** Its first version of the faster trimming would have rejected rows with unusual spaces. Reading what `csv` really does showed that before anything was committed, and there's a test for it now (C2).

AGENTS.md has the instructions it worked with.
