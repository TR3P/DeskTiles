//! Keeps the weather and the calendars up to date. Each is fetched on a thread of its own, only while
//! a tile shows it.
use super::app::WM_NEWS;
use super::{log, net};
use desktiles_core::calendar::Calendar;
use desktiles_core::layout::{Kind, Options, Place};
use desktiles_core::tiles::News;
use desktiles_core::weather::{self, Weather};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const EVERY: Duration = Duration::from_secs(15 * 60);

pub enum Data {
    Weather(Weather),
    Calendar(Calendar),
}

/// The answer from a thread.
pub enum Answer {
    Feed(String, Result<Data, String>),
    /// The tile, and the town that was found for it.
    Place(String, Result<Option<Place>, String>),
}

#[derive(Default)]
struct Feed {
    data: Option<Data>,
    failure: Option<String>,
    failures: u32,
    busy: bool,
    due: Option<Instant>,
}

pub struct Feeds {
    controller: isize,
    /// By address.
    all: HashMap<String, Feed>,
    /// Goes up with every answer, so tiles know that they are out of date.
    pub version: u64,
}

fn weather_url(p: &Place) -> String {
    format!("https://{}{}", weather::FORECAST_HOST, weather::forecast_path(p))
}

fn send(controller: isize, answer: Answer) {
    let answer = Box::into_raw(Box::new(answer));
    unsafe {
        if PostMessageW(Some(HWND(controller as _)), WM_NEWS, WPARAM(0), LPARAM(answer as isize)).is_err() {
            drop(Box::from_raw(answer));
        }
    }
}

impl Feeds {
    pub fn new(controller: HWND) -> Self {
        Self { controller: controller.0 as isize, all: HashMap::new(), version: 0 }
    }

    /// Fetches what the tiles need and don't have, and forgets the rest.
    pub fn update<'a>(&mut self, tiles: impl Iterator<Item = (Kind, &'a Options)>) {
        let mut wanted: HashMap<String, Kind> = HashMap::new();
        for (kind, o) in tiles {
            match kind {
                Kind::Weather => wanted.extend(o.place.as_ref().map(|p| (weather_url(p), kind))),
                Kind::Calendar if o.events => wanted.extend(o.calendars.iter().map(|c| (c.clone(), kind))),
                _ => {}
            }
        }
        // One that is being fetched stays, so it isn't fetched twice at once.
        self.all.retain(|url, f| f.busy || wanted.contains_key(url));
        for (url, kind) in wanted {
            let feed = self.all.entry(url.clone()).or_default();
            if feed.busy || feed.due.is_some_and(|d| d > Instant::now()) {
                continue;
            }
            feed.busy = true;
            let controller = self.controller;
            std::thread::spawn(move || {
                let result = net::get(&url).and_then(|bytes| match kind {
                    Kind::Weather => Weather::parse(&bytes).map(Data::Weather),
                    _ => Calendar::parse(&String::from_utf8_lossy(&bytes)).map(Data::Calendar),
                });
                send(controller, Answer::Feed(url, result));
            });
        }
    }

    pub fn arrived(&mut self, url: &str, result: Result<Data, String>) {
        self.version += 1;
        let Some(feed) = self.all.get_mut(url) else { return };
        feed.busy = false;
        let wait = match result {
            Ok(data) => {
                (feed.data, feed.failure, feed.failures) = (Some(data), None, 0);
                EVERY
            }
            Err(e) => {
                // The address stays out of the log.
                if feed.failures == 0 {
                    log::add(&format!("Update failed: {e}"));
                }
                (feed.failure, feed.failures) = (Some(e), feed.failures + 1);
                Duration::from_secs(30 << feed.failures.min(6)).min(EVERY)
            }
        };
        feed.due = Some(Instant::now() + wait);
    }

    /// The old weather stays while news can't be had.
    pub fn weather(&self, o: &Options) -> News<'_, Weather> {
        let Some(p) = &o.place else { return News::Unset };
        match self.all.get(&weather_url(p)) {
            Some(Feed { data: Some(Data::Weather(w)), .. }) => News::Here(w),
            Some(Feed { failure: Some(_), .. }) => News::Failed,
            _ => News::Loading,
        }
    }

    /// Why there is no weather, or no new weather.
    pub fn weather_failure(&self, o: &Options) -> Option<&str> {
        self.all.get(&weather_url(o.place.as_ref()?))?.failure.as_deref()
    }

    /// The calendars that were read, or why there are none.
    pub fn calendars(&self, o: &Options) -> Result<Vec<&Calendar>, News<'static, [desktiles_core::calendar::Occurrence]>> {
        if o.calendars.is_empty() {
            return Err(News::Unset);
        }
        let feeds: Vec<_> = o.calendars.iter().filter_map(|c| self.all.get(c)).collect();
        let read: Vec<_> = feeds.iter().filter_map(|f| if let Some(Data::Calendar(c)) = &f.data { Some(c) } else { None }).collect();
        match () {
            _ if !read.is_empty() => Ok(read),
            _ if feeds.iter().any(|f| f.failure.is_some()) => Err(News::Failed),
            _ => Err(News::Loading),
        }
    }

    /// How the last visit to the calendars went, in a few words.
    pub fn calendar_status(&self, o: &Options) -> String {
        let feeds: Vec<_> = o.calendars.iter().filter_map(|c| self.all.get(c)).collect();
        if let Some(e) = feeds.iter().find_map(|f| f.failure.clone()) {
            return e;
        }
        match feeds.iter().filter(|f| f.data.is_some()).count() {
            _ if o.calendars.is_empty() => String::new(),
            n if n == o.calendars.len() => "Connected".into(),
            _ => "Loading…".into(),
        }
    }

    /// Looks up a town for a tile.
    pub fn search(&self, tile: &str, query: &str) {
        let (controller, tile, query) = (self.controller, tile.to_string(), query.to_string());
        std::thread::spawn(move || {
            let mut found = Ok(None);
            for search in weather::searches(&query) {
                let url = format!("https://{}{}", weather::SEARCH_HOST, weather::search_path(&search));
                found = net::get(&url).and_then(|b| weather::pick_place(&b, &search));
                if !matches!(found, Ok(None)) {
                    break;
                }
            }
            // The town stays out of the log.
            match &found {
                Ok(None) => log::add("Town search: nothing found."),
                Err(e) => log::add(&format!("Town search failed: {e}")),
                _ => {}
            }
            send(controller, Answer::Place(tile, found));
        });
    }
}
