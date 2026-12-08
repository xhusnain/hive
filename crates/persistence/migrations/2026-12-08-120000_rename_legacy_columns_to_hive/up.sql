-- Gives the three columns that still had the old product name their Hive names.
ALTER TABLE windows RENAME COLUMN warp_ai_width TO hive_ai_width;
ALTER TABLE windows RENAME COLUMN warp_drive_index_width TO hive_drive_index_width;
ALTER TABLE folders RENAME COLUMN is_warp_pack TO is_hive_pack;
