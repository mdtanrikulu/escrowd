# agents

read this and SPEC.md before you do anything. the assignment is in SPEC.md.
RULES.md and INVARIANTS.md exist, read them too.

## what this is

escrowd. a payments engine in rust. reads a csv of transactions, prints the client accounts as csv.

    cargo run -- transactions.csv > accounts.csv

thats the only interface. no flags, no extra binaries. the crate is called escrowd.

## order of work

1. we go through what the spec leaves open. i decide each one, you write it into RULES.md
2. we agree the design. you add it under "layout" below
3. we write INVARIANTS.md from the rules and the design
4. then code

no code before RULES.md exists. no engine code before the design is agreed.

## how we work

- i decide, you propose
- RULES.md is the truth for behaviour. if a case isnt in there, stop and ask me. i answer, you add it to RULES.md, then you code
- when you ask me to decide something, give me the options and what a bank would do. one question at a time
- RULES.md and INVARIANTS.md stay short. one id per rule (like M1, D4), one id per invariant (like I1)
- dont touch INVARIANTS.md to make a test pass. ever
- if the spec examples and the spec text disagree, examples win
- do what i asked and nothing more. no bonus features, no surprise refactors
- "no code yet" means no code
- if i ask for a review or an audit, just report. dont change stuff until i say so

## what never goes in the repo

- SPEC.md stays local. its in .gitignore. never commit it, never stage it
- dont copy text from SPEC.md into code, comments, the readme, RULES.md or commit messages. say things in our own words
- dont use the example rows from SPEC.md as fixtures. we write our own sample data
- never name a company name, or its products, brands or domains. not in code, comments, the readme, commit messages or branch names
- before every commit run git status and make sure none of the above slipped in

## code

- readable > fast. if you have to pick, pick readable and tell me
- money is never a float. fixed-point integers and checked math only
- no unsafe. forbid(unsafe_code) at the crate root
- no unwrap / expect / panic / indexing that can blow up, except in tests
- no `as` casts that can lose data
- deps: csv and serde. proptest for tests. ask before adding anything else
- stdout is only the result csv. everything else goes to stderr
- the lib does the work, main stays tiny
- tests first for anything with logic in it
- small functions, boring names, doc comment on public stuff

## layout

    src/
      main.rs          the argument, opening the file, the exit code
      lib.rs           run() and writing the accounts
      transaction.rs   Transaction, Kind, ClientId, TxId
      money.rs         parsing, printing and checked math
      input.rs         the header and the rows, with csv and serde
      account.rs       one clients balances
      engine.rs        all accounts, the deposits and the used withdrawal ids
      error.rs         fatal errors and bad row reasons
    tests/
      fixtures.rs      runs the binary over every fixture
      cli.rs           rules a fixture cant show, like exit codes, stderr and O4
      invariants.rs    property tests
      csv_crate.rs     pins what csv 1.4.0 does with line numbers and quotes. a comment in the file says so
      fixtures/<rule-id>_<name>/
    examples/
      generate.rs      writes a big random input file, to measure time and memory

Cargo.lock is committed, so csv stays on the version we tested.

the types and the main functions:

    // lib.rs
    pub fn run(input: impl Read, output: impl Write, errors: impl Write) -> Result<(), FatalError>;
    fn write_accounts(output: impl Write, engine: &Engine) -> csv::Result<()>;
    fn is_closed_pipe(error: &csv::Error) -> bool;

    // transaction.rs
    pub type ClientId = u16;
    pub type TxId = u32;
    pub struct Transaction { pub client: ClientId, pub tx: TxId, pub kind: Kind }
    pub enum Kind { Deposit(Money), Withdrawal(Money), Dispute, Resolve, Chargeback }

    // money.rs
    pub struct Money(i64); // ten-thousandths
    impl Money {
        pub const ZERO: Money;
        pub fn parse_amount(text: &str) -> Result<Money, BadRow>; // always above zero
        pub fn checked_add(self, other: Money) -> Result<Money, BadRow>; // BadRow::Overflow
        pub fn checked_sub(self, other: Money) -> Result<Money, BadRow>;
    }
    impl Display for Money;

    // input.rs
    pub struct Row { pub number: u64, pub content: Result<Transaction, BadRow> } // csvs row number
    pub struct Rows<R> { reader: csv::Reader<R>, header: StringRecord, record: StringRecord }
    impl<R: Read> Rows<R> { pub fn new(input: R) -> Result<Self, FatalError>; } // checks the header
    impl<R: Read> Iterator for Rows<R> { type Item = Result<Row, FatalError>; }
    struct RawRow<'a> { kind, client, tx, amount: Option<&'a str> } // text only, read by serde
    fn check_header(header: &StringRecord) -> Result<(), FatalError>;
    fn parse_row(record: &StringRecord, header: &StringRecord) -> Result<Transaction, BadRow>;
    fn parse_id<T: FromStr>(text: &str) -> Option<T>; // plain digits only

    // account.rs
    pub struct Account { available: Money, held: Money, total: Money, locked: bool }
    impl Account {
        pub fn available(&self) -> Money; // same for held() and total()
        pub fn is_locked(&self) -> bool;
        pub(crate) fn deposit(&mut self, amount: Money) -> Result<(), BadRow>;
        pub(crate) fn withdraw(&mut self, amount: Money) -> Result<(), BadRow>;
        pub(crate) fn hold(&mut self, amount: Money) -> Result<(), BadRow>;        // dispute
        pub(crate) fn release(&mut self, amount: Money) -> Result<(), BadRow>;     // resolve
        pub(crate) fn charge_back(&mut self, amount: Money) -> Result<(), BadRow>; // also locks
        fn set_balances(&mut self, available: Money, held: Money) -> Result<(), BadRow>;
    }

    // engine.rs
    pub enum Outcome { Applied, Ignored(Reason) }
    pub enum Reason {
        NotEnoughFunds, AccountLocked, UnknownTx, WrongClient,
        AlreadyDisputed, ChargedBack, NotDisputed,
    }
    pub struct Engine { accounts: BTreeMap<ClientId, Account>, deposits: HashMap<TxId, Deposit>, withdrawals: HashSet<TxId> }
    struct Deposit { client: ClientId, amount: Money, state: DepositState }
    enum DepositState { Normal, Disputed, ChargedBack }
    impl Engine {
        pub fn new() -> Self;
        pub fn apply(&mut self, transaction: Transaction) -> Result<Outcome, BadRow>;
        pub fn accounts(&self) -> impl Iterator<Item = (ClientId, &Account)>; // sorted by client
    }

    // error.rs
    pub enum FatalError { Usage, Open(PathBuf, io::Error), Header, Read(csv::Error), Write(csv::Error) }
    pub enum BadRow {
        Unreadable, ExtraFields, UnknownType, BadClient, BadTx,
        MissingAmount, BadAmount, TooManyDecimals, ZeroAmount, AmountTooLarge,
        DuplicateTx, Overflow,
    }

how it fits together:

- csv is used as it is, with flexible(true), quoting(false) and trim(Trim::Headers). serde only reads the row as text. we trim the fields ourselves, because csv copies every row to do it. we check the header, the field count and every C and M rule ourselves
- the engine doesnt depend on input.rs. it decides what gets ignored, Account only does the math
- set_balances is the only writer of the balances. it works out total first, then writes all three or none. thats why storing total is safe, and a comment says so
- check order for a deposit or withdrawal: duplicate id, locked, then funds
- check order for a dispute: unknown tx, wrong client, already disputed or charged back, then locked
- check order for a resolve or chargeback: unknown tx, wrong client, then not disputed. a lock doesnt stop them
- every Reason has a unit test. ChargedBack is D11, AlreadyDisputed is only D7. disputing a withdrawal gives UnknownTx, because we only look for deposits
- nothing goes to stdout until the whole file is read (E2). the summary comes after the output
- E5 is handled in run(), right after write_accounts, which ends with a flush. closed stdout returns Ok with no summary, any other write error is fatal
- every deposit stays in memory, and the id of every withdrawal that went through. the readme says what that costs

## after every change

    cargo fmt
    cargo clippy --all-targets -- -D warnings
    cargo test

show me the output. dont tell me its done if any of these fail.

## tests

- unit tests next to the code
- fixtures go in tests/fixtures/<rule-id>_<name>/ with input.csv and expected.csv. one test runs the binary over all of them, ignoring spacing and row order
- every rule in RULES.md gets a fixture with its id in the name. rules a fixture cant show (exit codes, stderr, missing file, closed stdout) get a normal test with the rule id in the name instead
- every invariant gets a property test with its id in the name
- property test fails -> show me the smallest failing case first, then we talk

## readme

in this order: build/run/test, design, assumptions, correctness, error handling, safety, efficiency, concurrent server (design only), limits and what id do with more time, how i used ai.

only claim what the code and tests actually back up.
