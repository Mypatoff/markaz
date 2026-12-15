-- A centre's own look: its logo and photos for the website's banner, and the website's colour.
-- The pictures are kept in the database, so backups and restoring include them.

CREATE TABLE images (
    -- 'logo', or 'slide1' to 'slide4' (photos behind the banner's first four slides).
    name         TEXT    PRIMARY KEY
                         CHECK (name IN ('logo', 'slide1', 'slide2', 'slide3', 'slide4')),
    content_type TEXT    NOT NULL CHECK (content_type IN ('image/png', 'image/jpeg', 'image/webp')),
    data         BLOB    NOT NULL,
    updated_at   INTEGER NOT NULL
);

-- One of the colours offered on Settings > Website (`store::website::BRANDS`).
ALTER TABLE website ADD COLUMN brand TEXT NOT NULL DEFAULT 'teal';

-- The owner's "Getting started" list on the dashboard can be hidden before every step is done.
ALTER TABLE settings ADD COLUMN checklist_hidden INTEGER NOT NULL DEFAULT 0
    CHECK (checklist_hidden IN (0, 1));
