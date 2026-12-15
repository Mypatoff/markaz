-- More sections for the centre's website. Each is text the owner writes, one item per line as
-- "first part | second part". While a section is empty and show_samples is on, the website shows
-- sample text there (in the visitor's language), to be replaced by the centre's own.
ALTER TABLE website ADD COLUMN advantages TEXT NOT NULL DEFAULT '';
ALTER TABLE website ADD COLUMN results TEXT NOT NULL DEFAULT '';
ALTER TABLE website ADD COLUMN testimonials TEXT NOT NULL DEFAULT '';
ALTER TABLE website ADD COLUMN faq TEXT NOT NULL DEFAULT '';
ALTER TABLE website ADD COLUMN show_samples INTEGER NOT NULL DEFAULT 1 CHECK (show_samples IN (0, 1));
