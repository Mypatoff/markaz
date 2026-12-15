-- The centre's public website (the page at "/"): what the owner writes and what is shown.
-- Exactly one row.
CREATE TABLE website (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    -- Off: visitors who are not logged in go straight to the login page.
    published     INTEGER NOT NULL DEFAULT 1 CHECK (published IN (0, 1)),
    tagline       TEXT    NOT NULL DEFAULT '',
    about         TEXT    NOT NULL DEFAULT '',
    address       TEXT    NOT NULL DEFAULT '',
    -- A Google or Yandex Maps link (https only).
    map_url       TEXT    NOT NULL DEFAULT '',
    -- One phone number per line.
    phones        TEXT    NOT NULL DEFAULT '',
    hours         TEXT    NOT NULL DEFAULT '',
    telegram_url  TEXT    NOT NULL DEFAULT '',
    instagram_url TEXT    NOT NULL DEFAULT '',
    show_stats    INTEGER NOT NULL DEFAULT 1 CHECK (show_stats IN (0, 1)),
    show_prices   INTEGER NOT NULL DEFAULT 0 CHECK (show_prices IN (0, 1)),
    show_teachers INTEGER NOT NULL DEFAULT 0 CHECK (show_teachers IN (0, 1))
);
INSERT INTO website (id) VALUES (1);
