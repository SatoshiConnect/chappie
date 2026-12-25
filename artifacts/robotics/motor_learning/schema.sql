-- CHAPPIE Phase 7 SQLite schema (motor_learning.sqlite)

-- checkpoints
CREATE TABLE checkpoints (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    checkpoint_key TEXT UNIQUE NOT NULL,
    policy_key TEXT,
    skill TEXT,
    step INTEGER,
    path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    metrics_json TEXT,
    created_at REAL NOT NULL
);

-- decisions
CREATE TABLE decisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    skill TEXT NOT NULL,
    decision TEXT NOT NULL,
    from_policy TEXT,
    to_policy TEXT,
    reason TEXT,
    metrics_json TEXT,
    created_at REAL NOT NULL
);

-- episodes
CREATE TABLE episodes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    evaluation_id INTEGER,
    experiment_id INTEGER,
    policy_key TEXT,
    skill TEXT,
    seed INTEGER,
    return_value REAL,
    success INTEGER,
    mean_abs_error REAL,
    final_abs_error REAL,
    time_in_band_s REAL,
    effort_rms REAL,
    limit_violations INTEGER,
    steps INTEGER,
    hack_flags_json TEXT,
    retained INTEGER NOT NULL DEFAULT 1,
    retention_reason TEXT,
    created_at REAL NOT NULL
);

-- evaluations
CREATE TABLE evaluations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    policy_key TEXT NOT NULL,
    skill TEXT NOT NULL,
    experiment_id INTEGER,
    task TEXT,
    seeds_json TEXT,
    metrics_json TEXT,
    passed INTEGER NOT NULL,
    created_at REAL NOT NULL
);

-- experiments
CREATE TABLE experiments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    skill TEXT,
    task TEXT,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    seed INTEGER,
    model_path TEXT,
    git_commit TEXT,
    config_json TEXT,
    summary_json TEXT,
    wall_time_s REAL,
    created_at REAL NOT NULL
);

-- failure_events
CREATE TABLE failure_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    experiment_id INTEGER,
    evaluation_id INTEGER,
    policy_key TEXT,
    skill TEXT,
    seed INTEGER,
    kind TEXT NOT NULL,
    detail TEXT,
    return_value REAL,
    created_at REAL NOT NULL
);

-- policies
CREATE TABLE policies (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    policy_key TEXT UNIQUE NOT NULL,
    skill TEXT NOT NULL,
    kind TEXT NOT NULL,
    version INTEGER NOT NULL,
    status TEXT NOT NULL,
    path TEXT,
    sha256 TEXT,
    obs_dim INTEGER,
    action_dim INTEGER,
    hidden_json TEXT,
    parent_key TEXT,
    notes TEXT,
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL
);

-- skills
CREATE TABLE skills (
    name TEXT PRIMARY KEY,
    level INTEGER NOT NULL,
    task TEXT,
    status TEXT NOT NULL,
    description TEXT,
    joints_json TEXT,
    criteria_json TEXT,
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL
);

-- sqlite_sequence
CREATE TABLE sqlite_sequence(name,seq);
