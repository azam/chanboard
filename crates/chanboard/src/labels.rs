use std::pin::Pin;
use std::str::FromStr;
use std::sync::LazyLock;
use std::task::Poll;
use std::time::{SystemTime, UNIX_EPOCH};
use std::vec::IntoIter;

use fluent::{FluentArgs, FluentBundle, FluentError, FluentResource};
use fluent_fallback::Localization;
use fluent_fallback::generator::{
  BundleGenerator, BundleIterator, BundleStream, FluentBundleResult,
};
use fluent_fallback::types::ResourceId;
use futures::Stream;
use gpui_kit::component::date_picker::DateTime as DatePickerDateTime;
use gpui_kit::{App, SharedString};
use icu::calendar::Date;
use icu::datetime::DateTimeFormatter;
use icu::datetime::fieldsets::YMDET;
use icu::experimental::displaynames::DisplayNamesOptions;
use icu::experimental::displaynames::multi::LocaleDisplayNamesFormatter;
use icu::experimental::relativetime::options::Numeric;
use icu::experimental::relativetime::{RelativeTimeFormatter, RelativeTimeFormatterOptions};
use icu::locale::Locale;
use icu::locale::fallback::LocaleFallbacker;
use icu::time::zone::{UtcOffset, ZoneNameTimestamp};
use icu::time::{Time, TimeZone, ZonedDateTime};
use include_dir::{Dir, File};
use jiff::Timestamp as JiffTimestamp;
use jiff::tz::TimeZone as JiffTimeZone;
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use unic_langid::LanguageIdentifier;

use crate::app::{EMPTY, EMPTY_STRING};
use crate::assets::ASSETS;
use crate::error::Error;

pub(crate) static DEFAULT_LANG: LazyLock<LanguageIdentifier> =
  LazyLock::new(|| "ja".parse().expect("valid lang"));
pub(crate) static DEFAULT_LOCALE: LazyLock<Locale> =
  LazyLock::new(|| "ja-JP".parse().expect("valid locale"));
pub(crate) static DEFAULT_LANG_LOCALE: LazyLock<Locale> =
  LazyLock::new(|| "ja".parse().expect("valid lang"));

const LABELS_DIR: &str = "labels";
const LABELS_EXTENSION: &str = "ftl";

pub(crate) static AVAILABLE_LANGS: LazyLock<Vec<LanguageIdentifier>> = LazyLock::new(|| {
  let mut langs = label_files()
    .map(|(lang, _)| lang)
    .collect::<Vec<LanguageIdentifier>>();
  langs.sort();
  langs.dedup();
  langs
});

pub(crate) static AVAILABLE_LOCALES: LazyLock<Vec<Locale>> = LazyLock::new(|| {
  // TODO: rethink this
  [
    "en-US",
    "ja-JP",
    "zh-Hans-CN",
    "zh-Hans-TW",
    "zh-Hant-CN",
    "zh-Hant-TW",
  ]
  .iter()
  .map(|id| id.parse::<Locale>().expect("valid locale"))
  .collect()
});

/// Label files directly under `labels` in [`ASSETS`]. `labels/en.ftl` is the `en` locale.
fn label_files() -> impl Iterator<Item = (LanguageIdentifier, &'static File<'static>)> {
  ASSETS
    .get_dir(LABELS_DIR)
    .into_iter()
    .flat_map(Dir::files)
    .filter_map(|file| {
      let path = file.path();
      if path.extension()? != LABELS_EXTENSION {
        return None;
      }
      let lang = path.file_stem()?.to_str()?.parse().ok()?;
      Some((lang, file))
    })
}

fn label_file(lang: &LanguageIdentifier) -> Option<&'static File<'static>> {
  label_files()
    .find(|(file_lang, _)| file_lang == lang)
    .map(|(_, file)| file)
}
pub(crate) fn lang_local_name(value: &LanguageIdentifier) -> SharedString {
  let locale = value
    .to_string()
    .parse::<Locale>()
    .unwrap_or_else(|_| icu::locale::locale!("en-US"));
  lang_display_name(value, &locale)
}

pub(crate) fn lang_display_name(
  value: &LanguageIdentifier,
  display_locale: &Locale,
) -> SharedString {
  let Ok(locale) = value.to_string().parse() else {
    return SharedString::new(value.to_string());
  };
  let Ok(fmt) =
    LocaleDisplayNamesFormatter::try_new(display_locale.into(), DisplayNamesOptions::default())
  else {
    return SharedString::new(value.to_string());
  };
  SharedString::new(fmt.of(&locale))
}

pub(crate) fn locale_local_name(value: &Locale) -> SharedString {
  locale_display_name(value, value)
}

pub(crate) fn locale_display_name(value: &Locale, display_locale: &Locale) -> SharedString {
  let Ok(fmt) =
    LocaleDisplayNamesFormatter::try_new(display_locale.into(), DisplayNamesOptions::default())
  else {
    return SharedString::new(value.to_string());
  };
  SharedString::new(fmt.of(value))
}

/// One bundle per requested locale that has a label file. Locales without one are skipped.
pub(crate) struct AssetsBundleIter {
  locales: IntoIter<LanguageIdentifier>,
}

impl AssetsBundleIter {
  fn bundle(locale: LanguageIdentifier, file: &File<'_>) -> FluentBundleResult<FluentResource> {
    let mut bundle = FluentBundle::new(vec![locale]);
    let res_str = String::from_utf8_lossy(file.contents()).into_owned();
    let mut errs = vec![];
    let res = match FluentResource::try_new(res_str) {
      Ok(res) => res,
      Err((res, parser_errs)) => {
        errs.extend(parser_errs.into_iter().map(FluentError::from));
        res
      }
    };
    if let Err(add_errs) = bundle.add_resource(res) {
      errs.extend(add_errs);
    }
    if errs.is_empty() {
      Ok(bundle)
    } else {
      Err((bundle, errs))
    }
  }
}

impl Iterator for AssetsBundleIter {
  type Item = FluentBundleResult<FluentResource>;

  fn next(&mut self) -> Option<Self::Item> {
    loop {
      let locale = self.locales.next()?;
      if let Some(file) = label_file(&locale) {
        return Some(Self::bundle(locale, file));
      }
    }
  }
}

impl Stream for AssetsBundleIter {
  type Item = FluentBundleResult<FluentResource>;

  fn poll_next(self: Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> Poll<Option<Self::Item>> {
    Poll::Ready(self.get_mut().next())
  }
}

impl BundleIterator for AssetsBundleIter {}

impl BundleStream for AssetsBundleIter {}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct AssetsBundleGenerator;

impl BundleGenerator for AssetsBundleGenerator {
  type Resource = FluentResource;

  type LocalesIter = IntoIter<LanguageIdentifier>;

  type Iter = AssetsBundleIter;

  type Stream = AssetsBundleIter;

  // Each locale is a single file, so resource ids do not select files.
  fn bundles_iter(&self, locales: Self::LocalesIter, _: FxHashSet<ResourceId>) -> Self::Iter {
    AssetsBundleIter { locales }
  }

  fn bundles_stream(&self, locales: Self::LocalesIter, _: FxHashSet<ResourceId>) -> Self::Stream {
    AssetsBundleIter { locales }
  }
}

// NOTE: I use ICU and Fluent to understand how those two libraries work.
// It is much more easier to use jiff for datetime formatting and rust-i18n for labels because it is bundled with gpui.
// ICU library usage should be contained internally here. Functions called by others should use jiff.
pub(crate) struct Labels {
  locale: Locale,
  l10n: Localization<AssetsBundleGenerator, Vec<LanguageIdentifier>>,
  icu_time_zone: TimeZone,
  jiff_time_zone: JiffTimeZone,
  datetime_medium: DateTimeFormatter<YMDET>,
  relative_time_long_second: RelativeTimeFormatter,
  relative_time_long_minute: RelativeTimeFormatter,
  relative_time_long_hour: RelativeTimeFormatter,
  relative_time_long_day: RelativeTimeFormatter,
  relative_time_long_month: RelativeTimeFormatter,
  relative_time_long_year: RelativeTimeFormatter,
}

impl Labels {
  pub(crate) fn try_new(
    lang_id: Option<String>,
    locale_id: Option<String>,
    time_zone: Option<JiffTimeZone>,
    _: &mut App,
  ) -> Result<Self, Error> {
    // lang
    let lang_locale = lang_id
      .as_deref()
      .map(Locale::try_from_str)
      .and_then(Result::ok)
      .unwrap_or(DEFAULT_LANG_LOCALE.clone());
    let fallbacker = LocaleFallbacker::new();
    let mut fallback_iter = fallbacker
      .for_config(Default::default())
      .fallback_for(lang_locale.clone().into());
    let mut lang_chain = vec![];
    loop {
      let data_locale = fallback_iter.get();
      if data_locale.is_unknown() {
        break;
      }
      lang_chain.push(
        data_locale
          .into_locale()
          .id
          .to_string()
          .parse::<LanguageIdentifier>()?,
      );
      fallback_iter.step();
    }
    if lang_chain.is_empty() {
      lang_chain.push(DEFAULT_LANG.clone());
    } else if let Some(last) = lang_chain.last()
      && !AVAILABLE_LANGS.contains(last)
    {
      lang_chain.push(DEFAULT_LANG.clone());
    }
    println!("Labels::try_new lang_chain: {:?}", lang_chain);
    let l10n = Localization::with_env(
      Vec::<ResourceId>::new(),
      true,
      lang_chain,
      AssetsBundleGenerator,
    );

    // locale
    let locale = locale_id
      .as_deref()
      .map(Locale::try_from_str)
      .and_then(Result::ok)
      .unwrap_or(DEFAULT_LOCALE.clone());
    let jiff_time_zone = time_zone.unwrap_or_else(JiffTimeZone::system);
    let icu_time_zone = to_icu_time_zone(&jiff_time_zone).unwrap_or_else(|| TimeZone::UNKNOWN);
    let datetime_medium = DateTimeFormatter::try_new(locale.clone().into(), YMDET::medium())
      .expect("failed initializing DateTimeFormatter");
    let relative_time_long_second = RelativeTimeFormatter::try_new_long_second(
      locale.clone().into(),
      RelativeTimeFormatterOptions::default().with_numeric(Numeric::Auto),
    )
    .expect("failed initializing RelativeTimeFormatter");
    let relative_time_long_minute = RelativeTimeFormatter::try_new_long_minute(
      locale.clone().into(),
      RelativeTimeFormatterOptions::default().with_numeric(Numeric::Auto),
    )
    .expect("failed initializing RelativeTimeFormatter");
    let relative_time_long_hour = RelativeTimeFormatter::try_new_long_hour(
      locale.clone().into(),
      RelativeTimeFormatterOptions::default().with_numeric(Numeric::Auto),
    )
    .expect("failed initializing RelativeTimeFormatter");
    let relative_time_long_day = RelativeTimeFormatter::try_new_long_day(
      locale.clone().into(),
      RelativeTimeFormatterOptions::default().with_numeric(Numeric::Auto),
    )
    .expect("failed initializing RelativeTimeFormatter");
    let relative_time_long_month = RelativeTimeFormatter::try_new_long_month(
      locale.clone().into(),
      RelativeTimeFormatterOptions::default().with_numeric(Numeric::Auto),
    )
    .expect("failed initializing RelativeTimeFormatter");
    let relative_time_long_year = RelativeTimeFormatter::try_new_long_month(
      locale.clone().into(),
      RelativeTimeFormatterOptions::default().with_numeric(Numeric::Auto),
    )
    .expect("failed initializing RelativeTimeFormatter");

    Ok(Self {
      locale,
      l10n,
      icu_time_zone,
      jiff_time_zone,
      datetime_medium,
      relative_time_long_second,
      relative_time_long_minute,
      relative_time_long_hour,
      relative_time_long_day,
      relative_time_long_month,
      relative_time_long_year,
    })
  }

  /// The formatted label, or `id` itself when no requested locale has a value for it.
  pub(crate) fn get(&self, id: impl Into<LabelId>) -> SharedString {
    let id = Into::<LabelId>::into(id);
    let mut errors = Vec::new();
    match self
      .l10n
      .bundles()
      .format_value_sync(id.as_ref(), None, &mut errors)
    {
      Ok(Some(value)) => SharedString::new(value),
      Ok(None) => {
        // println!("Labels::get no label");
        match id {
          LabelId::Shared(id) | LabelId::Static(id) => id,
        }
      }
      Err(err) => {
        println!("Labels::get error: {:?}", err);
        match id {
          LabelId::Shared(id) | LabelId::Static(id) => id,
        }
      }
    }
  }

  /// The formatted label with its variables set from `args`, or `id` itself when no requested
  /// locale has a value for it.
  pub(crate) fn get_with(&self, id: impl Into<LabelId>, args: &FluentArgs) -> SharedString {
    let id = Into::<LabelId>::into(id);
    let mut errors = Vec::new();
    match self
      .l10n
      .bundles()
      .format_value_sync(id.as_ref(), Some(args), &mut errors)
    {
      Ok(Some(value)) => SharedString::new(value),
      Ok(None) => match id {
        LabelId::Shared(id) | LabelId::Static(id) => id,
      },
      Err(err) => {
        println!("Labels::get_with error: {:?}", err);
        match id {
          LabelId::Shared(id) | LabelId::Static(id) => id,
        }
      }
    }
  }

  pub(crate) fn get_all<I, T>(&self, ids: I) -> Vec<SharedString>
  where
    I: IntoIterator<Item = T>,
    T: Into<LabelId>,
  {
    ids.into_iter().map(|item| self.get(item)).collect()
  }

  #[inline(always)]
  pub(crate) fn format_epoch_ms_string(
    &self,
    date_time_format: DateTimeFormat,
    epoch_ms: i64,
  ) -> String {
    match date_time_format {
      DateTimeFormat::EpochMilliseconds => self.epoch_milliseconds(epoch_ms),
      DateTimeFormat::EpochSeconds => self.epoch_seconds(epoch_ms),
      DateTimeFormat::Timestamp => self.timestamp(epoch_ms),
      DateTimeFormat::DateTimeMedium => self.datetime_medium(epoch_ms),
      DateTimeFormat::RelativeTimeLong => self.relative_time_long(epoch_ms),
    }
  }

  #[inline(always)]
  pub(crate) fn date_picker_formatter_string(
    &self,
    time_zone: &JiffTimeZone,
  ) -> impl Fn(DatePickerDateTime) -> String + 'static {
    // TODO: fix other parts that converts tz like this
    let icu_time_zone = to_icu_time_zone(time_zone);
    let datetime_medium = self.datetime_medium.clone();
    move |value| {
      // TODO: Range not supported yet
      let DatePickerDateTime::Single(Some(cdt)) = value else {
        return EMPTY_STRING;
      };
      let zdt = ZonedDateTime {
        date: Date::try_new_iso(cdt.year().into(), cdt.month() as u8, cdt.day() as u8)
          .expect("failed creating date"),
        time: Time::try_new(
          cdt.hour() as u8,
          cdt.minute() as u8,
          cdt.second() as u8,
          cdt.subsec_nanosecond() as u32,
        )
        .expect("failed creating time"),
        zone: icu_time_zone.clone(),
      };
      datetime_medium.format(&zdt).to_string()
    }
  }

  #[inline(always)]
  pub(crate) fn date_picker_formatter(
    &self,
    time_zone: &JiffTimeZone,
  ) -> impl Fn(DatePickerDateTime) -> SharedString + 'static {
    // TODO: fix other parts that converts tz like this
    let Some(iana_id) = time_zone
      .primary_iana_name()
      .or_else(|| time_zone.iana_name())
    else {
      panic!();
    };
    let icu_time_zone = TimeZone::from_iana_id(iana_id);
    let datetime_medium = self.datetime_medium.clone();
    move |value| {
      // TODO: Range not supported yet
      let DatePickerDateTime::Single(Some(cdt)) = value else {
        return EMPTY;
      };
      let zdt = ZonedDateTime {
        date: Date::try_new_iso(cdt.year().into(), cdt.month() as u8, cdt.day() as u8)
          .expect("failed creating date"),
        time: Time::try_new(
          cdt.hour() as u8,
          cdt.minute() as u8,
          cdt.second() as u8,
          cdt.subsec_nanosecond() as u32,
        )
        .expect("failed creating time"),
        zone: icu_time_zone.clone(),
      };
      SharedString::from(datetime_medium.format(&zdt).to_string())
    }
  }

  #[inline(always)]
  pub(crate) fn format_epoch_ms(
    &self,
    date_time_format: DateTimeFormat,
    epoch_ms: i64,
  ) -> SharedString {
    SharedString::new(self.format_epoch_ms_string(date_time_format, epoch_ms))
  }

  #[inline(always)]
  fn datetime_medium(&self, epoch_ms: i64) -> String {
    self
      .datetime_medium
      .format(&self.convert_epoch(epoch_ms))
      .to_string()
  }

  #[inline(always)]
  fn relative_time_long(&self, epoch_ms: i64) -> String {
    // TODO: use jiff timespan
    let now = now().expect("failed getting system time");
    let diff = epoch_ms - now;
    if diff.abs() < 60_000 {
      self
        .relative_time_long_second
        .format(fixed_decimal::Decimal::from(diff / 1_000))
        .to_string()
    } else if diff.abs() < 3_600_000 {
      self
        .relative_time_long_minute
        .format(fixed_decimal::Decimal::from(diff / 60_000))
        .to_string()
    } else if diff.abs() < 86_400_000 {
      self
        .relative_time_long_hour
        .format(fixed_decimal::Decimal::from(diff / 3_600_000))
        .to_string()
    } else {
      self
        .relative_time_long_day
        .format(fixed_decimal::Decimal::from(diff / 86_400_000))
        .to_string()
    }
  }

  #[inline(always)]
  fn timestamp(&self, epoch_ms: i64) -> String {
    JiffTimestamp::from_millisecond(epoch_ms)
      .expect("failed covnerting to timestamp")
      .to_string()
  }

  #[inline(always)]
  fn epoch_milliseconds(&self, epoch_ms: i64) -> String {
    epoch_ms.to_string()
  }

  #[inline(always)]
  fn epoch_seconds(&self, epoch_ms: i64) -> String {
    (epoch_ms / 1_000).to_string()
  }

  fn convert_epoch(
    &self,
    epoch_ms: i64,
  ) -> icu::time::ZonedDateTime<
    icu::calendar::Iso,
    icu::time::TimeZoneInfo<icu::time::zone::models::AtTime>,
  > {
    let jiff_zdt = JiffTimestamp::from_millisecond(epoch_ms)
      .expect("timestamp conversion failed")
      .to_zoned_datetime(self.jiff_time_zone.clone());
    // ICU by itself do not have a way to get the timezone offset at an instant/timestamp, so jiff is used
    let utc_offset =
      UtcOffset::try_from_seconds(jiff_zdt.offset().seconds()).expect("invalid utc offset");
    let timezone = self
      .icu_time_zone
      .with_offset(Some(utc_offset))
      .with_zone_name_timestamp(ZoneNameTimestamp::from_epoch_seconds(
        epoch_ms.div_euclid(1000),
      ));
    let jiff_date = jiff_zdt.date();
    let jiff_time = jiff_zdt.time();
    ZonedDateTime {
      date: Date::try_new_iso(
        jiff_date.year().into(),
        jiff_date.month() as u8,
        jiff_date.day() as u8,
      )
      .expect("failed creating date"),
      time: Time::try_new(
        jiff_time.hour() as u8,
        jiff_time.minute() as u8,
        jiff_time.second() as u8,
        jiff_time.subsec_nanosecond() as u32,
      )
      .expect("failed creating time"),
      zone: timezone,
    }
  }
}

#[inline]
fn to_icu_time_zone(time_zone: &JiffTimeZone) -> Option<TimeZone> {
  let Some(iana_id) = time_zone
    .primary_iana_name()
    .or_else(|| time_zone.iana_name())
  else {
    return None;
  };
  Some(TimeZone::from_iana_id(iana_id))
}

#[inline]
fn now() -> Result<i64, Error> {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_err(|_| Error::SystemTime)?
    .as_millis()
    .try_into()
    .map_err(|_| Error::SystemTime)
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub(crate) enum LabelId {
  Shared(SharedString),
  Static(SharedString),
}

impl AsRef<str> for LabelId {
  fn as_ref(&self) -> &str {
    match self {
      LabelId::Shared(id) => id.as_str(),
      LabelId::Static(id) => id.as_str(),
    }
  }
}

impl From<&'static str> for LabelId {
  fn from(value: &'static str) -> Self {
    Self::Static(SharedString::new_static(value))
  }
}

impl From<String> for LabelId {
  fn from(value: String) -> Self {
    Self::Shared(value.into())
  }
}

impl From<SharedString> for LabelId {
  fn from(value: SharedString) -> Self {
    Self::Shared(value)
  }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DateTimeFormat {
  EpochMilliseconds,
  EpochSeconds,
  Timestamp,
  DateTimeMedium,
  RelativeTimeLong,
}

impl DateTimeFormat {
  const NAME_EPOCH_MILLISECONDS: &'static str = "epoch_milliseconds";
  const NAME_EPOCH_SECONDS: &'static str = "epoch_seconds";
  const NAME_TIMESTAMP: &'static str = "timestamp";
  const NAME_DATE_TIME_MEDIUM: &'static str = "date_time_medium";
  const NAME_RELATIVE_TIME_LONG: &'static str = "relative_time_long";

  pub(crate) fn name(&self) -> &'static str {
    match self {
      Self::EpochMilliseconds => Self::NAME_EPOCH_MILLISECONDS,
      DateTimeFormat::EpochSeconds => Self::NAME_EPOCH_SECONDS,
      DateTimeFormat::Timestamp => Self::NAME_TIMESTAMP,
      DateTimeFormat::DateTimeMedium => Self::NAME_DATE_TIME_MEDIUM,
      DateTimeFormat::RelativeTimeLong => Self::NAME_RELATIVE_TIME_LONG,
    }
  }
}

impl FromStr for DateTimeFormat {
  type Err = Error;

  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      Self::NAME_EPOCH_MILLISECONDS => Ok(Self::EpochMilliseconds),
      Self::NAME_EPOCH_SECONDS => Ok(Self::EpochSeconds),
      Self::NAME_TIMESTAMP => Ok(Self::Timestamp),
      Self::NAME_DATE_TIME_MEDIUM => Ok(Self::DateTimeMedium),
      Self::NAME_RELATIVE_TIME_LONG => Ok(Self::RelativeTimeLong),
      _ => Err(Error::InvalidDateTimeFormat),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn locale(id: &str) -> LanguageIdentifier {
    id.parse::<LanguageIdentifier>().unwrap()
  }

  fn app_name(bundle: &FluentBundle<FluentResource>) -> String {
    let message = bundle.get_message("app_name").unwrap();
    let mut errors = Vec::new();
    let value = bundle.format_pattern(message.value().unwrap(), None, &mut errors);
    assert!(errors.is_empty());
    value.into_owned()
  }

  #[test]
  fn get_formats_the_label_or_returns_the_id() {
    let cx = gpui_kit::TestAppContext::single();
    let (en, ja) = cx.update(|app| {
      (
        Labels::try_new(
          Some("en".into()),
          Some("en-US".into()),
          Some(JiffTimeZone::system()),
          app,
        )
        .unwrap(),
        Labels::try_new(
          Some("ja".into()),
          Some("ja-JP".into()),
          Some(JiffTimeZone::system()),
          app,
        )
        .unwrap(),
      )
    });
    assert_eq!(en.get("app_name"), "ChanBoard");
    assert_eq!(ja.get("app_name"), "ちゃんボード");
    assert_eq!(en.get("menu_bar-about"), "About ChanBoard");
    assert_eq!(en.get("boards_tree-import"), "Add site");
    assert_eq!(en.get("boards_tree-delete_title"), "Delete site");
    assert_eq!(en.get("import_boards-title"), "Import boards");
    assert_eq!(en.get("threads_table-title"), "Threads");
    assert_eq!(en.get("posts-title"), "Posts");
    assert_eq!(ja.get("boards_tree-delete_title"), "サイトを削除");
    assert_eq!(
      en.get("threads_reload_interval-disabled"),
      "Thread list reload (seconds) (disabled)"
    );
    assert_eq!(
      ja.get("threads_reload_interval-disabled"),
      "スレ一覧の再読み込み間隔(秒) (無効)"
    );
    let mut count_args = FluentArgs::new();
    count_args.set("count", 1);
    assert_eq!(
      en.get_with("posts-count", &count_args),
      "\u{2068}1\u{2069} post"
    );
    count_args.set("count", 2);
    assert_eq!(
      en.get_with("posts-count", &count_args),
      "\u{2068}2\u{2069} posts"
    );
    assert_eq!(
      ja.get_with("posts-count", &count_args),
      "\u{2068}2\u{2069}レス"
    );
    assert_eq!(en.get("missing-label"), "missing-label");
    assert_eq!(en.get(String::from("app_name")), en.get("app_name"));
    let mut args = FluentArgs::new();
    args.set("name", "5ch");
    assert_eq!(
      en.get_with("boards_tree-delete_confirm", &args),
      "Delete \u{2068}5ch\u{2069} with all its boards, threads and posts?"
    );
    assert_eq!(
      ja.get_with("boards_tree-delete_confirm", &args),
      "\u{2068}5ch\u{2069}と、その板・スレ・レスをすべて削除しますか?"
    );
  }

  /// Message keys and term names of one label file. Terms are listed without the leading `-`.
  fn label_keys(file: &File<'_>) -> (FxHashSet<String>, FxHashSet<String>) {
    let text = String::from_utf8_lossy(file.contents()).into_owned();
    let resource = FluentResource::try_new(text)
      .unwrap_or_else(|(_, errors)| panic!("{}: {errors:?}", file.path().display()));
    let mut messages = FxHashSet::default();
    let mut terms = FxHashSet::default();
    for entry in resource.entries() {
      match entry {
        fluent_syntax::ast::Entry::Message(message) => {
          messages.insert(message.id.name.to_string());
        }
        fluent_syntax::ast::Entry::Term(term) => {
          terms.insert(term.id.name.to_string());
        }
        _ => {}
      }
    }
    (messages, terms)
  }

  #[test]
  fn every_locale_defines_the_same_labels_and_terms() {
    let locales: Vec<_> = label_files().collect();
    assert!(!locales.is_empty());
    let (first_lang, first_file) = &locales[0];
    let (first_messages, first_terms) = label_keys(first_file);
    for (lang, file) in &locales[1..] {
      let (messages, terms) = label_keys(file);
      let mut missing: Vec<_> = first_messages.difference(&messages).collect();
      missing.sort();
      assert!(
        missing.is_empty(),
        "{lang} is missing labels {missing:?} of {first_lang}"
      );
      let mut extra: Vec<_> = messages.difference(&first_messages).collect();
      extra.sort();
      assert!(
        extra.is_empty(),
        "{first_lang} is missing labels {extra:?} of {lang}"
      );
      let mut missing_terms: Vec<_> = first_terms.symmetric_difference(&terms).collect();
      missing_terms.sort();
      assert!(
        missing_terms.is_empty(),
        "{first_lang} and {lang} differ in terms {missing_terms:?}"
      );
    }
  }

  #[test]
  fn every_label_has_a_value_in_every_locale() {
    for (lang, file) in label_files() {
      let bundle = AssetsBundleIter::bundle(lang.clone(), file)
        .unwrap_or_else(|(_, errors)| panic!("{lang}: {errors:?}"));
      let (messages, _) = label_keys(file);
      for id in &messages {
        let has_value = bundle
          .get_message(id)
          .is_some_and(|message| message.value().is_some());
        assert!(has_value, "{lang} label {id} has no value");
      }
    }
  }

  #[test]
  fn available_label_locales_come_from_label_files() {
    let locales = AVAILABLE_LANGS
      .iter()
      .cloned()
      .collect::<Vec<LanguageIdentifier>>();
    assert_eq!(locales, [locale("en"), locale("ja")]);
  }

  #[test]
  fn bundles_follow_requested_locales_and_skip_missing_files() {
    let requested = vec![locale("ja"), locale("fr"), locale("en")];
    let bundles: Vec<_> = AssetsBundleGenerator
      .bundles_iter(requested.into_iter(), FxHashSet::default())
      .map(|bundle| match bundle {
        Ok(bundle) => bundle,
        Err((_, errors)) => panic!("bundle errors: {errors:?}"),
      })
      .collect();
    assert_eq!(bundles.len(), 2);
    assert_eq!(bundles[0].locales, [locale("ja")]);
    assert_eq!(app_name(&bundles[0]), "ちゃんボード");
    assert_eq!(bundles[1].locales, [locale("en")]);
    assert_eq!(app_name(&bundles[1]), "ChanBoard");
  }
}
