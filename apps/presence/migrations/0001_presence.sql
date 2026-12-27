CREATE TABLE presence_latest (
    user_id TEXT NOT NULL,
    target_type TEXT NOT NULL CHECK (target_type IN ('device', 'web_app')),
    target_id TEXT NOT NULL,
    last_seen_at INTEGER NOT NULL,
    device_commit_sha TEXT,
    PRIMARY KEY (user_id, target_type, target_id)
);

CREATE TABLE presence_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id TEXT NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT NOT NULL,
    seen_at INTEGER NOT NULL
);

CREATE INDEX presence_events_seen_at ON presence_events (seen_at);
CREATE INDEX presence_events_target ON presence_events (user_id, target_type, target_id, seen_at);
