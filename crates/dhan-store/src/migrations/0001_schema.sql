-- Dhanboard's schema: 19 tables where the Python app had 25.
--
-- Folded in from the Python schema:
--   member_addresses                -> members.addresses (JSON list)
--   price_cache                     -> assets.price_* columns
--   fd_details                      -> deposits, keyed by its asset
--   member_tax_profiles, income_items -> tax_years (income as a JSON object)
--   allocation_plan, job_runs, statement_reminders, interest_rates -> settings (one JSON value per key)
--
-- Money is integer paise, except where the Python app kept rupees as floats (tax_years,
-- loss_carryforwards). Dates are 'YYYY-MM-DD'; times are UTC, 'YYYY-MM-DD HH:MM:SS.ffffff'
-- as the Python app wrote them (except in the job_runs setting). Booleans are 0 or 1. Kinds
-- are their upper-case names.

CREATE TABLE members (
    id          INTEGER PRIMARY KEY,
    pan         TEXT    NOT NULL UNIQUE,
    name        TEXT    NOT NULL,
    is_default  INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    -- Email addresses whose statements belong to this member; no address has two members.
    addresses   TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(addresses)),
    created_at  TEXT    NOT NULL
) STRICT;

CREATE TABLE assets (
    id                INTEGER PRIMARY KEY,
    member_id         INTEGER REFERENCES members (id),
    name              TEXT    NOT NULL,
    identifier        TEXT,
    mfapi_scheme_code TEXT,
    scheme_category   TEXT,
    asset_type        TEXT    NOT NULL,
    asset_class       TEXT    NOT NULL,
    currency          TEXT    NOT NULL DEFAULT 'INR',
    is_active         INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    notes             TEXT,
    created_at        TEXT    NOT NULL,
    -- The last price looked up; none until one is.
    price_inr         INTEGER,
    price_fetched_at  TEXT,
    price_source      TEXT,
    price_is_stale    INTEGER NOT NULL DEFAULT 0 CHECK (price_is_stale IN (0, 1))
) STRICT;
CREATE INDEX assets_member ON assets (member_id);

CREATE TABLE deposits (
    asset_id          INTEGER PRIMARY KEY REFERENCES assets (id) ON DELETE CASCADE,
    bank              TEXT    NOT NULL,
    fd_type           TEXT    NOT NULL,
    principal_amount  INTEGER NOT NULL,
    interest_rate_pct REAL    NOT NULL,
    compounding       TEXT    NOT NULL,
    start_date        TEXT    NOT NULL,
    maturity_date     TEXT    NOT NULL,
    maturity_amount   INTEGER,
    is_matured        INTEGER NOT NULL DEFAULT 0 CHECK (is_matured IN (0, 1)),
    tds_applicable    INTEGER NOT NULL DEFAULT 1 CHECK (tds_applicable IN (0, 1)),
    notes             TEXT,
    created_at        TEXT    NOT NULL
) STRICT;

CREATE TABLE transactions (
    id             INTEGER PRIMARY KEY,
    txn_id         TEXT    NOT NULL UNIQUE,
    asset_id       INTEGER NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    type           TEXT    NOT NULL,
    date           TEXT    NOT NULL,
    units          REAL,
    price_per_unit REAL,
    forex_rate     REAL,
    -- Signed: negative out of pocket, positive received.
    amount_inr     INTEGER NOT NULL,
    charges_inr    INTEGER NOT NULL DEFAULT 0,
    lot_id         TEXT,
    notes          TEXT,
    created_at     TEXT    NOT NULL
) STRICT;
CREATE INDEX transactions_asset_date ON transactions (asset_id, date);
CREATE INDEX transactions_date ON transactions (date);
CREATE INDEX transactions_lot ON transactions (lot_id);

CREATE TABLE valuations (
    id         INTEGER PRIMARY KEY,
    asset_id   INTEGER NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    date       TEXT    NOT NULL,
    value_inr  INTEGER NOT NULL,
    source     TEXT    NOT NULL DEFAULT 'manual',
    notes      TEXT,
    created_at TEXT    NOT NULL
) STRICT;
CREATE INDEX valuations_asset ON valuations (asset_id);

CREATE TABLE cas_snapshots (
    id               INTEGER PRIMARY KEY,
    asset_id         INTEGER NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    date             TEXT    NOT NULL,
    closing_units    REAL    NOT NULL,
    nav_price_inr    INTEGER NOT NULL,
    market_value_inr INTEGER NOT NULL,
    total_cost_inr   INTEGER NOT NULL,
    created_at       TEXT    NOT NULL
) STRICT;
CREATE INDEX cas_snapshots_asset ON cas_snapshots (asset_id);

CREATE TABLE goals (
    id                       INTEGER PRIMARY KEY,
    name                     TEXT    NOT NULL,
    target_amount_inr        INTEGER NOT NULL,
    target_date              TEXT    NOT NULL,
    assumed_return_pct       REAL    NOT NULL DEFAULT 12.0,
    monthly_contribution_inr INTEGER NOT NULL DEFAULT 0,
    notes                    TEXT,
    created_at               TEXT    NOT NULL
) STRICT;

CREATE TABLE goal_allocations (
    id             INTEGER PRIMARY KEY,
    goal_id        INTEGER NOT NULL REFERENCES goals (id) ON DELETE CASCADE,
    asset_id       INTEGER NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    allocation_pct INTEGER NOT NULL,
    UNIQUE (goal_id, asset_id)
) STRICT;
CREATE INDEX goal_allocations_asset ON goal_allocations (asset_id);

CREATE TABLE tax_years (
    id               INTEGER PRIMARY KEY,
    member_id        INTEGER NOT NULL REFERENCES members (id),
    fy_label         TEXT    NOT NULL,
    -- The total income typed for the year, in rupees; 0 when none was.
    total_income_inr REAL    NOT NULL DEFAULT 0.0,
    -- Rough yearly income in paise by kind (SALARY, RENT, OTHER, UNSPLIT).
    income           TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(income)),
    created_at       TEXT    NOT NULL,
    updated_at       TEXT    NOT NULL,
    UNIQUE (member_id, fy_label)
) STRICT;

CREATE TABLE tax_payments (
    id          INTEGER PRIMARY KEY,
    member_id   INTEGER NOT NULL REFERENCES members (id),
    fy_label    TEXT    NOT NULL,
    kind        TEXT    NOT NULL,
    description TEXT,
    paid_on     TEXT,
    reference   TEXT,
    amount_inr  INTEGER NOT NULL,
    created_at  TEXT    NOT NULL
) STRICT;
CREATE INDEX tax_payments_member ON tax_payments (member_id);

CREATE TABLE loss_carryforwards (
    id               INTEGER PRIMARY KEY,
    member_id        INTEGER NOT NULL REFERENCES members (id),
    fy_label         TEXT    NOT NULL,
    loss_type        TEXT    NOT NULL,
    amount_inr       REAL    NOT NULL,
    remaining_inr    REAL    NOT NULL,
    expires_fy_label TEXT    NOT NULL,
    date_of_filing   TEXT,
    created_at       TEXT    NOT NULL,
    updated_at       TEXT    NOT NULL,
    UNIQUE (member_id, fy_label, loss_type)
) STRICT;

CREATE TABLE import_batches (
    id           INTEGER PRIMARY KEY,
    source       TEXT    NOT NULL,
    filename     TEXT,
    member_id    INTEGER REFERENCES members (id),
    period_start TEXT,
    period_end   TEXT,
    inserted     INTEGER NOT NULL,
    skipped      INTEGER NOT NULL,
    pruned       INTEGER NOT NULL,
    changes      INTEGER NOT NULL,
    created_at   TEXT    NOT NULL,
    undone_at    TEXT
) STRICT;
CREATE INDEX import_batches_member ON import_batches (member_id);

-- One row an import wrote, as it was before and after (JSON objects; null where none).
CREATE TABLE import_changes (
    id         INTEGER PRIMARY KEY,
    batch_id   INTEGER NOT NULL REFERENCES import_batches (id) ON DELETE CASCADE,
    table_name TEXT    NOT NULL,
    row_id     INTEGER NOT NULL,
    asset_id   INTEGER NOT NULL,
    before     TEXT CHECK (before IS NULL OR json_valid(before)),
    after      TEXT CHECK (after IS NULL OR json_valid(after))
) STRICT;
CREATE INDEX import_changes_batch ON import_changes (batch_id);
CREATE INDEX import_changes_asset ON import_changes (asset_id);

CREATE TABLE inbox_files (
    id          INTEGER PRIMARY KEY,
    message_key TEXT    NOT NULL,
    -- SHA-256 of the file as sent.
    digest      TEXT    NOT NULL,
    filename    TEXT    NOT NULL,
    sender      TEXT    NOT NULL,
    subject     TEXT    NOT NULL,
    received_at TEXT,
    kind        TEXT,
    member_id   INTEGER REFERENCES members (id),
    -- waiting, saved, matched, dismissed or duplicate
    status      TEXT    NOT NULL,
    reasons     TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(reasons)),
    added       INTEGER NOT NULL DEFAULT 0,
    matched     INTEGER NOT NULL DEFAULT 0,
    batch_id    INTEGER REFERENCES import_batches (id),
    created_at  TEXT    NOT NULL,
    updated_at  TEXT    NOT NULL,
    UNIQUE (message_key, digest)
) STRICT;
CREATE INDEX inbox_files_digest ON inbox_files (digest);
CREATE INDEX inbox_files_status ON inbox_files (status);

CREATE TABLE inbox_messages (
    id          INTEGER PRIMARY KEY,
    message_key TEXT    NOT NULL UNIQUE,
    status      TEXT    NOT NULL,
    reason      TEXT,
    created_at  TEXT    NOT NULL
) STRICT;

-- Family information: accounts, documents and contacts, each a set of named fields.
CREATE TABLE family_info (
    id          INTEGER PRIMARY KEY,
    member_id   INTEGER REFERENCES members (id),
    category    TEXT    NOT NULL,
    label       TEXT    NOT NULL,
    fields_json TEXT,
    notes       TEXT,
    created_at  TEXT    NOT NULL
) STRICT;
CREATE INDEX family_info_member ON family_info (member_id);

CREATE TABLE portfolio_snapshots (
    id                INTEGER PRIMARY KEY,
    member_id         INTEGER REFERENCES members (id),
    date              TEXT    NOT NULL,
    total_value_paise INTEGER NOT NULL,
    breakdown_json    TEXT    NOT NULL DEFAULT '{}',
    created_at        TEXT    NOT NULL
) STRICT;
-- One per member and day, and one per day for the household (member_id null).
CREATE UNIQUE INDEX portfolio_snapshots_member_date
    ON portfolio_snapshots (coalesce(member_id, 0), date);
CREATE INDEX portfolio_snapshots_date ON portfolio_snapshots (date);

CREATE TABLE itr_returns (
    id             INTEGER PRIMARY KEY,
    member_id      INTEGER NOT NULL REFERENCES members (id),
    fy_label       TEXT    NOT NULL,
    ay_label       TEXT    NOT NULL,
    -- 0 for the first return, then 1, 2 ... for each revision.
    revision       INTEGER NOT NULL DEFAULT 0,
    form_type      TEXT    NOT NULL DEFAULT 'ITR2',
    status         TEXT    NOT NULL DEFAULT 'draft',
    input_json     TEXT,
    draft_json     TEXT,
    output_json    TEXT,
    schema_version TEXT,
    generated_at   TEXT,
    created_at     TEXT    NOT NULL,
    updated_at     TEXT    NOT NULL,
    UNIQUE (member_id, ay_label, revision)
) STRICT;
CREATE INDEX itr_returns_ay ON itr_returns (ay_label);

-- One JSON value per key:
--   allocation_plan      {"equity_pct", "debt_pct", "gold_pct", "band_pts"}; none: no targets, band 5
--   job_runs             {job: {"last": run, "last_ok": run}}, each run {"started_at",
--                        "finished_at", "ok", "detail"}; these times are the computer's local
--                        clock, as the Python scheduler wrote them, not UTC
--   statement_reminders  [{"member_id", "kind", "hidden_until"}], days by the local clock
--   interest_rates       [{"instrument", "rate_pct", "effective_from", "effective_to", "fy_label"}]
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL CHECK (json_valid(value))
) STRICT;
