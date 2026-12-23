-- SCHEMA_0001
CREATE TABLE IF NOT EXISTS board_sets (
  id INTEGER PRIMARY KEY,
  position INTEGER NOT NULL CHECK (position >= 0),
  board_type TEXT NOT NULL CHECK (LENGTH(board_type) > 0),
  title TEXT NOT NULL CHECK (LENGTH(title) > 0),
  server TEXT,
  attrs BLOB,
  UNIQUE (position),
  UNIQUE (title)
);
CREATE TABLE IF NOT EXISTS boards (
  board_set_id INTEGER NOT NULL REFERENCES board_sets(id) ON DELETE CASCADE,
  id INTEGER PRIMARY KEY,
  key TEXT NOT NULL CHECK (LENGTH(key) > 0),
  title TEXT NOT NULL CHECK (LENGTH(title) > 0),
  server TEXT,
  is_deleted INTEGER NOT NULL DEFAULT 0 CHECK (is_deleted IN (0, 1)),
  fetched_at INTEGER,
  attrs BLOB,
  UNIQUE (board_set_id, key)
);
CREATE TABLE IF NOT EXISTS threads (
  board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  id INTEGER PRIMARY KEY,
  key TEXT NOT NULL CHECK (LENGTH(key) > 0),
  title TEXT,
  created_at INTEGER NOT NULL,
  fetched_at INTEGER,
  post_count INTEGER DEFAULT NULL,
  is_deleted INTEGER NOT NULL DEFAULT 0 CHECK (is_deleted IN (0, 1)),
  is_archived INTEGER NOT NULL DEFAULT 0 CHECK (is_archived IN (0, 1)),
  attrs BLOB,
  UNIQUE (board_id, key)
);
CREATE TABLE IF NOT EXISTS posts (
  board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
  id INTEGER PRIMARY KEY,
  position INTEGER NOT NULL CHECK (position >= 0),
  title TEXT,
  user_name TEXT,
  user_id TEXT,
  body TEXT,
  created_at INTEGER,
  fetched_at INTEGER,
  is_deleted INTEGER NOT NULL DEFAULT 0 CHECK (is_deleted IN (0, 1)),
  is_archived INTEGER NOT NULL DEFAULT 0 CHECK (is_archived IN (0, 1)),
  attrs BLOB,
  UNIQUE (board_id, thread_id, position)
);
CREATE TABLE IF NOT EXISTS categories (
  board_set_id INTEGER NOT NULL REFERENCES board_sets(id) ON DELETE CASCADE,
  id INTEGER PRIMARY KEY,
  position INTEGER NOT NULL CHECK (position >= 0),
  title TEXT,
  attrs BLOB,
  UNIQUE (board_set_id, position)
);
CREATE TABLE IF NOT EXISTS category_boards (
  category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
  board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  id INTEGER PRIMARY KEY,
  position INTEGER NOT NULL CHECK (position >= 0),
  attrs BLOB,
  UNIQUE (category_id, board_id, position)
);
-- Indices
CREATE INDEX IF NOT EXISTS threads_board_id ON threads (board_id);
CREATE INDEX IF NOT EXISTS threads_board_id_id ON threads (board_id, id);
CREATE INDEX IF NOT EXISTS threads_board_id_title ON threads (board_id, title);
CREATE INDEX IF NOT EXISTS threads_board_id_created_at ON threads (board_id, created_at);
CREATE INDEX IF NOT EXISTS threads_board_id_fetched_at ON threads (board_id, fetched_at);
CREATE INDEX IF NOT EXISTS threads_board_id_post_count ON threads (board_id, post_count);
CREATE INDEX IF NOT EXISTS threads_board_id_is_deleted ON threads (board_id, is_deleted);
CREATE INDEX IF NOT EXISTS posts_thread_fetched_at ON posts (thread_id, fetched_at);
CREATE INDEX IF NOT EXISTS posts_thread_position ON posts (thread_id, position);
CREATE INDEX IF NOT EXISTS boards_board_set_id_title ON boards (board_set_id, title);
CREATE INDEX IF NOT EXISTS boards_board_set_id_id ON boards (board_set_id, id);
CREATE INDEX IF NOT EXISTS category_boards_board_id ON category_boards (board_id);
CREATE INDEX IF NOT EXISTS category_boards_category_id_position ON category_boards (category_id, position);
-- Make sure category_boards are joining from same board set
CREATE TRIGGER IF NOT EXISTS category_boards_same_board_set_insert
BEFORE INSERT ON category_boards
FOR EACH ROW
WHEN (
  SELECT board_set_id FROM categories WHERE id = NEW.category_id
) != (
  SELECT board_set_id FROM boards WHERE id = NEW.board_id
)
BEGIN
  SELECT RAISE(ABORT, 'category and board belong to different board sets');
END;
CREATE TRIGGER IF NOT EXISTS category_boards_same_board_set_update
BEFORE UPDATE ON category_boards
FOR EACH ROW
WHEN (
  SELECT board_set_id FROM categories WHERE id = NEW.category_id
) != (
  SELECT board_set_id FROM boards WHERE id = NEW.board_id
)
BEGIN
  SELECT RAISE(ABORT, 'category and board belong to different board sets');
END;
-- Make sure posts belong to the thread's board
CREATE TRIGGER IF NOT EXISTS posts_same_board_insert
BEFORE INSERT ON posts
FOR EACH ROW
WHEN NEW.board_id != (SELECT board_id FROM threads WHERE id = NEW.thread_id)
BEGIN
  SELECT RAISE(ABORT, 'post and thread belong to different boards');
END;
CREATE TRIGGER IF NOT EXISTS posts_same_board_update
BEFORE UPDATE ON posts
FOR EACH ROW
WHEN NEW.board_id != (SELECT board_id FROM threads WHERE id = NEW.thread_id)
BEGIN
  SELECT RAISE(ABORT, 'post and thread belong to different boards');
END;
