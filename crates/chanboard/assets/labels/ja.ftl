### 用語
###
### { -term } で参照する。先頭の "-" を除いた名前がメッセージ ID と重ならないようにする。
### UI が直接参照する語は下のメッセージに置く。

-app-name = ちゃんボード
-board-set = サイト
-board = 板
-thread = スレ
-post = レス
-menu = メニュー
-window = ウィンドウ
-settings = 設定
-help = ヘルプ
-import = インポート
-url = URL
-title = タイトル
-update = 更新
-delete = 削除
-rename = 名前を変更
-maximize = 最大化
-minimize = 最小化
-restore = 元のサイズに戻す
-starred = お気に入り
-font = フォント
-datetime-range = 期間

### 共通の操作
###
### UI が参照し、他のメッセージからは { quit } のように使う。

quit = 終了
close = 閉じる
save = 保存
cancel = キャンセル
refresh = リフレッシュ

### メッセージ

## 共通
app_name = { -app-name }
default = デフォルト
language = 言語
locale = ロケール
time_zone = タイムゾーン

## プレースホルダー
placeholder-not_set = 未設定
placeholder-not_selected = 未選択
placeholder-empty = 空
placeholder-select = 選択してください

## アプリメニュー (app/menu.rs)
menu-window = { -window }
menuitem-maximize = { -maximize }
menuitem-minimize = { -minimize }
menuitem-restore = { -restore }
menuitem-quit = { quit }

## メニューバー (app/ui/menu.rs)
menu_bar-menu = { -menu }
menu_bar-settings = { -settings }
menu_bar-pause_jobs = 更新を一時停止
menu_bar-resume_jobs = 更新を再開
menu_bar-about = { -app-name }について
menu_bar-scheduled_threads = 定期更新中の{ -thread }
menu_bar-help = { -help }

## バージョン情報
about-title = { -app-name }について

## 設定ウィンドウ (app/ui/settings.rs)
settings-title = { -settings }
settings-display-title = 表示
post_font = { -post }の{ -font }

## 板ツリー (app/ui/boards.rs)
boards_tree-all = { -board }一覧
# スレッド一覧の列と同じ語。訳し分けできるよう ID は分けてある。
boards_tree-starred = { -starred }
boards_tree-scheduled = 定期更新
boards_tree-import = { -board-set }を追加
boards_tree-update = { -update }
boards_tree-rename = { -rename }
boards_tree-update_interval = 更新間隔を変更
boards_tree-delete = { -delete }
boards_tree-delete_title = { -board-set }を削除
# $name はボードセット名
boards_tree-delete_confirm = { $name }と、その{ -board }・{ -thread }・{ -post }をすべて削除しますか?

## ボードセット名の変更 (app/ui/rename_board_set.rs)
rename_board_set-title = { -board-set }名を変更
rename_board_set-empty = 名前を入力してください

## 更新間隔の変更 (app/ui/update_interval.rs)
update_interval-title = 更新間隔を変更
update_interval-seconds = 間隔(秒)
update_interval-invalid = 1から86400までの秒数を入力してください

## 板のインポート (app/ui/import_boards.rs)
import_boards-title = { -board }をインポート
import_boards-name = { -board-set }名
import_boards-import_type = { -import }形式
import_boards-url = { -url }
import_boards-import = { -import }
import_type-bbsmenu = bbsmenu

## スレッド一覧 (app/ui/threads.rs)
threads_table-title = { -title }
threads_table-schedule = { -thread }を定期的に更新
threads_table-filter = 絞り込む
threads_table-columns = 列
threads_column-key = キー
threads_column-title = { -title }
threads_column-created_at = 作成日時
threads_column-fetched_at = 取得日時
threads_column-post_count = { -post }数
threads_column-fetched_post_at = { -post }取得日時
threads_column-fetched_post_count = 取得{ -post }数
threads_column-velocity = 勢い
threads_column-is_archived = アーカイブ済み
threads_column-is_deleted = 削除
threads_column-is_starred = { -starred }
threads_column-is_scheduled = 定期更新
threads_filter-created_at_range = { threads_column-created_at }
threads_filter-fetched_at_range = { threads_column-fetched_at }
threads_filter-fetched_post_at_range = { threads_column-fetched_post_at }

## レス (app/ui/posts.rs)
posts-title = { -post }
# $count は開いているスレッドのレス数。日本語の名詞は数で形が変わらない。
posts-count = { $count }{ -post }
posts-open_link = ブラウザで開く
posts-copy_link = リンクをコピー
posts-copy_title = タイトルをコピー
posts-schedule = { -post }を定期的に更新
# スレッドにタイトルがないときに表示
posts-untitled = (無題)

## リンク検出
link_detection = リンク検出
# 例は各モードが認識する形式
link_detection-strict = 厳格 (http://)
link_detection-lenient = 寛容 (ttp://)
link_detection-loose = 緩い (example.com)
link_detection-none = なし

## サムネイルのサイズ
thumbnail_size = サムネイルのサイズ
# 単位はピクセル
thumbnail_size-small = 小 (80x80)
thumbnail_size-medium = 中 (160x160)
thumbnail_size-large = 大 (320x320)

## 画像のユーザーエージェント
image_user_agent = 画像のユーザーエージェント

## スレッド一覧の再読み込み間隔
threads_reload_interval = { -thread }一覧の再読み込み間隔(秒)
# 間隔が 0 のときに表示
threads_reload_interval-disabled = { threads_reload_interval } (無効)

## 配色
color_scheme = 配色
color_scheme-light = ライト
color_scheme-dark = ダーク

## レイアウトの方向
axis-vertical = 縦
axis-horizontal = 横

## 画像ビューア (ui/image_viewer.rs)
image_viewer-title = 画像ビューワ
image_viewer-fit = 全体表示
image_viewer-zoom = ズーム

## 定期更新中のスレッド (ui/scheduled_threads.rs)
scheduled_threads-title = 定期更新中の{ -thread }
scheduled_threads-board_set = { -board-set }
scheduled_threads-board = { -board }
scheduled_threads-created_at = 作成日時
scheduled_threads-thread = { -thread }
scheduled_threads-remove = { -delete }
