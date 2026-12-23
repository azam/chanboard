# ChanBoard | ちゃんボード

[![Version](https://img.shields.io/github/v/release/azam/chanboard?filter=chanboard-v*&label=version)](https://github.com/azam/chanboard/releases/latest)
[![GitHub stars](https://img.shields.io/github/stars/azam/chanboard)](https://github.com/azam/chanboard/stargazers)

![ChanBoard icon](crates/chanboard/assets/icons/app.svg)

ChanBoard is a desktop viewer for 5ch and other 2ch-style boards. It shows the board list, the threads of a board, and the posts of a thread, and it can update boards and threads on a schedule. Posts with pictures show thumbnails, and the interface is available in English and Japanese.

ChanBoard（ちゃんボード）は、5ちゃんねるなど 2ちゃんねる型掲示板のデスクトップビューアーです。板一覧、板のスレッド一覧、スレッドのレスを表示し、板とスレッドを定期的に更新できます。画像付きのレスはサムネイルで表示され、画面は英語と日本語に対応しています。

## Download | ダウンロード

Latest release: [GitHub Releases](https://github.com/azam/chanboard/releases/latest)

- Linux AppImage (x86_64): [chanboard-x86_64.AppImage](https://github.com/azam/chanboard/releases/latest/download/chanboard-x86_64.AppImage)
- Debian Package (x86_64): [chanboard-x86_64.deb](https://github.com/azam/chanboard/releases/latest/download/chanboard-x86_64.deb)
- Windows (x86_64): [chanboard.exe](https://github.com/azam/chanboard/releases/latest/download/chanboard.exe)
- macOS (Apple Silicon): [chanboard.app.zip](https://github.com/azam/chanboard/releases/latest/download/chanboard.app.zip)

最新版は [GitHub Releases](https://github.com/azam/chanboard/releases/latest) からダウンロードできます。上のリンクは各 OS 向けの最新版です。

## kanichan

[![Version](https://img.shields.io/github/v/release/azam/chanboard?filter=kanichan-v*&label=version)](https://github.com/azam/chanboard)
[![GitHub stars](https://img.shields.io/github/stars/azam/chanboard)](https://github.com/azam/chanboard/stargazers)
[![crates.io](https://img.shields.io/crates/v/kanichan)](https://crates.io/crates/kanichan)
[![docs.rs](https://img.shields.io/docsrs/kanichan)](https://docs.rs/kanichan)

kanichan is the Rust library behind ChanBoard. It reads the board list, `subject.txt`, and `dat` files of 2ch-style boards, and stores boards, threads, and posts in SQLite. Stored data can be searched with query expressions and ordered by any field.

kanichan は ChanBoard の基盤となる Rust ライブラリです。2ちゃんねる型掲示板の板一覧、`subject.txt`、`dat` を読み込み、板、スレッド、レスを SQLite に保存します。保存したデータはクエリ式で検索し、任意の項目で並べ替えられます。

## License | ライセンス

MIT License. See [LICENSE](LICENSE).

MIT ライセンスです。[LICENSE](LICENSE) を参照してください。
