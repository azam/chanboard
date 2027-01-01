### Terms
###
### Private vocabulary, referenced as { -term }. A term cannot share a name with
### a message: this bundle stores both in one table, and the leading "-" is not
### part of that name.
###
### $capitalization is "lowercase" inside a sentence and "uppercase" for a label.
### $count selects the plural form. Omitted parameters use the default variant.

-app-name = ChanBoard
-url = URL

-board-set =
    { $capitalization ->
        [lowercase] site
       *[uppercase] Site
    }

-board =
    { $count ->
        [one] { $capitalization ->
                [lowercase] board
               *[uppercase] Board
            }
       *[other] { $capitalization ->
                [lowercase] boards
               *[uppercase] Boards
            }
    }

-thread =
    { $count ->
        [one] { $capitalization ->
                [lowercase] thread
               *[uppercase] Thread
            }
       *[other] { $capitalization ->
                [lowercase] threads
               *[uppercase] Threads
            }
    }

-post =
    { $count ->
        [one] { $capitalization ->
                [lowercase] post
               *[uppercase] Post
            }
       *[other] { $capitalization ->
                [lowercase] posts
               *[uppercase] Posts
            }
    }

-menu =
    { $capitalization ->
        [lowercase] menu
       *[uppercase] Menu
    }

-window =
    { $capitalization ->
        [lowercase] window
       *[uppercase] Window
    }

-settings =
    { $capitalization ->
        [lowercase] settings
       *[uppercase] Settings
    }

-help =
    { $capitalization ->
        [lowercase] help
       *[uppercase] Help
    }

-import =
    { $capitalization ->
        [lowercase] import
       *[uppercase] Import
    }

-title =
    { $capitalization ->
        [lowercase] title
       *[uppercase] Title
    }

-update =
    { $capitalization ->
        [lowercase] update
       *[uppercase] Update
    }

-delete =
    { $capitalization ->
        [lowercase] delete
       *[uppercase] Delete
    }

-rename =
    { $capitalization ->
        [lowercase] rename
       *[uppercase] Rename
    }

-maximize =
    { $capitalization ->
        [lowercase] maximize
       *[uppercase] Maximize
    }

-minimize =
    { $capitalization ->
        [lowercase] minimize
       *[uppercase] Minimize
    }

-restore =
    { $capitalization ->
        [lowercase] restore
       *[uppercase] Restore
    }

-starred =
    { $capitalization ->
        [lowercase] starred
       *[uppercase] Starred
    }

-font =
    { $capitalization ->
        [lowercase] font
       *[uppercase] Font
    }

-datetime-range =
    { $capitalization ->
        [lowercase] range
       *[uppercase] Range
    }

### Shared actions
###
### Looked up by the UI, and reused from other messages as { quit }.

quit = Quit
close = Close
save = Save
cancel = Cancel
refresh = Refresh

### Messages

## Common
app_name = { -app-name }
default = Default
language = Language
locale = Locale
time_zone = Time zone

## Placeholders
placeholder-not_set = Not set
placeholder-not_selected = Not selected
placeholder-empty = Empty
placeholder-select = Select

## App menu (app/menu.rs)
menu-window = { -window }
menuitem-maximize = { -maximize }
menuitem-minimize = { -minimize }
menuitem-restore = { -restore }
menuitem-quit = { quit }

## Menu bar (app/ui/menu.rs)
menu_bar-menu = { -menu }
menu_bar-settings = { -settings }
menu_bar-pause_jobs = Pause updates
menu_bar-resume_jobs = Resume updates
menu_bar-about = About { -app-name }
menu_bar-scheduled_threads = Scheduled { -thread(capitalization: "lowercase") }s
menu_bar-help = { -help }

## About window
about-title = About { -app-name }

## Settings window (app/ui/settings.rs)
settings-title = { -settings }
settings-display-title = Display
post_font = { -post(capitalization: "uppercase") } { -font(capitalization: "lowercase") }

## Boards tree (app/ui/boards.rs)
boards_tree-all = All
# Same English as the thread column, kept separate so a locale can use a different word.
boards_tree-starred = { -starred }
boards_tree-scheduled = Scheduled
boards_tree-import = Add { -board-set(capitalization: "lowercase") }
boards_tree-update = { -update }
boards_tree-rename = { -rename }
boards_tree-update_interval = Change update interval
boards_tree-delete = { -delete }
boards_tree-delete_title = Delete { -board-set(capitalization: "lowercase") }
# $name is the board set's name.
boards_tree-delete_confirm = { -delete } { $name } with all its { -board(capitalization: "lowercase") }, { -thread(capitalization: "lowercase") } and { -post(capitalization: "lowercase") }?

## Rename board set dialog (app/ui/rename_board_set.rs)
rename_board_set-title = Rename { -board-set(capitalization: "lowercase") }
rename_board_set-empty = The name cannot be empty

## Update interval dialog (app/ui/update_interval.rs)
update_interval-title = Change update interval
update_interval-seconds = Interval (seconds)
update_interval-invalid = Enter a number of seconds from 1 to 86400

## Import boards dialog (app/ui/import_boards.rs)
import_boards-title = { -import } { -board(capitalization: "lowercase") }
import_boards-name = { -board-set(capitalization: "uppercase") } name
import_boards-import_type = { -import } type
import_boards-url = { -url }
import_boards-import = { -import }
import_type-bbsmenu = bbsmenu

## Threads table (app/ui/threads.rs)
threads_table-title = { -thread }
threads_table-schedule = Update { -thread(capitalization: "lowercase") } on a schedule
threads_table-filter = Filter
threads_table-columns = Columns
threads_column-key = Key
threads_column-title = { -title }
threads_column-created_at = Created
threads_column-fetched_at = Fetched
threads_column-post_count = { -post }
threads_column-fetched_post_at = { -post } fetched
threads_column-fetched_post_count = Fetched { -post(capitalization: "lowercase") }
threads_column-velocity = Velocity
threads_column-is_archived = Archived
threads_column-is_deleted = Deleted
threads_column-is_starred = { -starred }
threads_column-is_scheduled = Scheduled
threads_filter-created_at_range = { threads_column-created_at }
threads_filter-fetched_at_range = { threads_column-fetched_at }
threads_filter-fetched_post_at_range = { threads_column-fetched_post_at }

## Posts (app/ui/posts.rs)
posts-title = { -post }
# $count is the number of posts loaded for the open thread.
posts-count =
    { $count ->
        [one] { $count } post
       *[other] { $count } posts
    }
posts-open_link = Open in browser
posts-copy_link = Copy link
posts-copy_title = Copy title
posts-schedule = Update { -post(capitalization: "lowercase") } on a schedule
# Shown when a thread has no title.
posts-untitled = (Untitled)

## Link detection
link_detection = Link detection
# The examples show what each mode recognizes.
link_detection-strict = Strict (http://)
link_detection-lenient = Lenient (ttp://)
link_detection-loose = Loose (example.com)
link_detection-none = None

## Thumbnail size
thumbnail_size = Thumbnail size
# Sizes are in pixels.
thumbnail_size-small = Small (80x80)
thumbnail_size-medium = Medium (160x160)
thumbnail_size-large = Large (320x320)

## Image user agent
image_user_agent = Image user agent

## Threads reload interval
threads_reload_interval = Thread list reload (seconds)
# Shown instead when the interval is 0.
threads_reload_interval-disabled = { threads_reload_interval } (disabled)

## Color scheme
color_scheme = Color scheme
color_scheme-light = Light
color_scheme-dark = Dark

## Layout axis
axis-vertical = Vertical
axis-horizontal = Horizontal

## Image viewer (ui/image_viewer.rs)
image_viewer-title = Image viewer
image_viewer-fit = Fit
image_viewer-zoom = Zoom

## Scheduled threads (ui/scheduled_threads.rs)
scheduled_threads-title = Scheduled { -thread(capitalization: "lowercase") }s
scheduled_threads-board_set = { -board-set }
scheduled_threads-board = { -board }
scheduled_threads-created_at = Created
scheduled_threads-thread = { -thread }
scheduled_threads-remove = { -delete }
