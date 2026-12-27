//! Finds where the QR codes in a message's pictures lead. Scammers use them
//! because a link inside a picture can't be read as text.
//!
//! Pictures come from strangers, so each one is held to a size before it is
//! decoded, and only the names of the sites are kept. Pictures on the web are
//! never loaded: that would tell the sender the message was read.

use crate::phishing::web_host;
use image::{DynamicImage, GenericImageView, ImageFormat, ImageReader, Limits};
use reqwest::Url;
use std::collections::BTreeSet;
use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// More than one or two pictures in a message are nearly always decoration.
const MAX_PER_MESSAGE: usize = 3;
pub(crate) const MAX_PICTURE_BYTES: usize = 2 * 1024 * 1024;
const MAX_BYTES_PER_CHECK: usize = 30 * 1024 * 1024;
/// Larger than any phone's screenshot, in pixels.
const MAX_SIDE: u32 = 6_000;
const MAX_DECODED_BYTES: u64 = 128 * 1024 * 1024;
/// Codes are read at this size or smaller, which keeps the work for one picture short.
const READ_SIDE: u32 = 1_200;
/// Each code has three corner marks. `rqrr` tries every pair of marks with every
/// other mark, so a picture full of them would keep it busy for hours.
const MAX_MARKS: usize = 24;
const MAX_SITES: usize = 10;

/// What mail programs show in a message.
const KINDS: &[(&str, &str)] =
    &[("image/png", "png"), ("image/jpeg", "jpg"), ("image/jpeg", "jpeg"), ("image/jpg", "jpg"), ("image/gif", "gif"), ("image/webp", "webp")];

/// A picture in a message that hasn't been downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Picture {
    /// What the mail service calls it.
    pub id: String,
    pub size: usize,
}

impl Picture {
    /// None unless it is a kind of picture this can read. The sender chose both the
    /// kind and the name, and mail programs go by either.
    pub(crate) fn new(kind: &str, name: &str, id: &str, size: u64) -> Option<Self> {
        let (kind, name) = (kind.to_lowercase(), name.to_lowercase());
        let shown = KINDS.iter().any(|(k, ending)| kind == *k || name.rsplit_once('.').is_some_and(|(_, e)| e == *ending));
        (shown && !id.is_empty()).then(|| Picture { id: id.into(), size: usize::try_from(size).unwrap_or(usize::MAX) })
    }
}

/// What happened to the pictures in one check of an account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    pub read: usize,
    pub left_out: usize,
}

/// Keeps one check of an account from downloading too much.
pub(crate) struct Allowance {
    bytes_left: usize,
    pub count: Count,
}

impl Default for Allowance {
    fn default() -> Self {
        Allowance { bytes_left: MAX_BYTES_PER_CHECK, count: Count::default() }
    }
}

/// What was found in one message's pictures.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Codes {
    pub sites: Vec<String>,
    /// False if a later check could find more: this one's allowance ran out, or
    /// a picture couldn't be downloaded.
    pub complete: bool,
}

impl Allowance {
    /// Downloads and reads one message's pictures. `download` gives None if the
    /// picture couldn't be had.
    pub(crate) fn read(&mut self, pictures: &[Picture], mut download: impl FnMut(&Picture) -> Option<Vec<u8>>) -> Codes {
        let (mut found, mut complete) = (BTreeSet::new(), true);
        self.count.left_out += pictures.len().saturating_sub(MAX_PER_MESSAGE);
        for picture in pictures.iter().take(MAX_PER_MESSAGE) {
            if picture.size > MAX_PICTURE_BYTES {
                self.count.left_out += 1;
                continue;
            }
            let bytes = if picture.size <= self.bytes_left { download(picture) } else { None };
            let Some(bytes) = bytes else {
                self.count.left_out += 1;
                complete = false;
                continue;
            };
            // The size was only what the service said.
            self.bytes_left = self.bytes_left.saturating_sub(bytes.len().max(picture.size));
            match sites(&bytes) {
                Some(sites) => {
                    self.count.read += 1;
                    found.extend(sites);
                }
                None => self.count.left_out += 1,
            }
        }
        Codes { sites: found.into_iter().take(MAX_SITES).collect(), complete }
    }
}

/// The sites that a picture's QR codes lead to. None if it can't be read as a picture.
fn sites(bytes: &[u8]) -> Option<Vec<String>> {
    if bytes.len() > MAX_PICTURE_BYTES {
        return None;
    }
    // A crafted picture may trip a check inside the decoders. That mustn't end the scan.
    catch_unwind(AssertUnwindSafe(|| Some(codes(&decode(bytes)?)?.iter().filter_map(|text| site(text)).collect()))).ok().flatten()
}

/// None if it can't be read as a picture, or is too large.
pub(crate) fn decode_safely(bytes: &[u8]) -> Option<DynamicImage> {
    catch_unwind(AssertUnwindSafe(|| decode(bytes))).ok().flatten()
}

fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.format().filter(|f| matches!(f, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let (width, height) = picture.dimensions();
    Some(if width.max(height) > READ_SIDE { picture.thumbnail(READ_SIDE, READ_SIDE) } else { picture })
}

/// The text of every QR code in the picture, dark on light or light on dark.
/// None if it has too many corner marks to look for codes in a reasonable time.
fn codes(picture: &DynamicImage) -> Option<Vec<String>> {
    let picture = picture.to_luma_alpha8();
    let (width, height) = picture.dimensions();
    // Mail is shown on white, which is what see-through parts then look like.
    let shade = |x: usize, y: usize| {
        let [grey, alpha] = picture.get_pixel(x as u32, y as u32).0.map(u32::from);
        ((grey * alpha + 255 * (255 - alpha)) / 255) as u8
    };
    let read = |inverted: bool| -> Option<Vec<String>> {
        let fill = |x, y| if inverted { 255 - shade(x, y) } else { shade(x, y) };
        let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width as usize, height as usize, fill);
        let white = rqrr::PreparedImage::prepare_from_bitmap(1, 1, |_, _| false).get_pixel_at(0, 0);
        let dark = Bitmap::new(width as usize, height as usize, |x, y| prepared.get_pixel_at(x, y) != white);
        if dark.corner_marks() > MAX_MARKS {
            return None;
        }
        Some(prepared.detect_grids().iter().filter_map(|grid| Some(grid.decode().ok()?.1)).collect())
    };
    let found = read(false)?;
    if found.is_empty() { read(true) } else { Some(found) }
}

/// The black and white picture that `rqrr` works on.
struct Bitmap {
    width: usize,
    dark: Vec<bool>,
}

impl Bitmap {
    fn new(width: usize, height: usize, is_dark: impl Fn(usize, usize) -> bool) -> Self {
        Bitmap { width, dark: (0..width * height).map(|at| is_dark(at % width, at / width)).collect() }
    }

    /// How many corner marks `rqrr` could find: a ring around a separate square,
    /// seen in one row as dark and light runs of about 1, 1, 3, 1 and 1. It uses
    /// the same test (`detect.rs`), so this is never too low.
    fn corner_marks(&self) -> usize {
        let (region, sizes) = self.regions();
        let mut rings = BTreeSet::new();
        for row in 0..self.dark.len() / self.width {
            let start = row * self.width;
            // Where each run of one color begins, and where the row ends.
            let row_is = |x: usize| self.dark[start + x];
            let edges: Vec<usize> = (0..=self.width).filter(|&x| x == 0 || x == self.width || row_is(x) != row_is(x - 1)).collect();
            for run in edges.windows(6).filter(|run| row_is(run[0]) && has_mark_proportions(run)) {
                let [left, square, right] = [run[0], run[2], run[4]].map(|x| region[start + x]);
                let share = sizes[square] * 100 / sizes[right];
                if left == right && square != right && 10 < share && share < 70 {
                    rings.insert(right);
                }
            }
        }
        rings.len()
    }

    /// The connected dark region each dark pixel is in, and the size of each region.
    fn regions(&self) -> (Vec<usize>, Vec<usize>) {
        const NONE: usize = usize::MAX;
        let (mut region, mut sizes) = (vec![NONE; self.dark.len()], Vec::new());
        let mut waiting = Vec::new();
        for first in 0..self.dark.len() {
            if !self.dark[first] || region[first] != NONE {
                continue;
            }
            let this = sizes.len();
            sizes.push(0);
            region[first] = this;
            waiting.push(first);
            while let Some(at) = waiting.pop() {
                sizes[this] += 1;
                let column = at % self.width;
                let beside = [(column > 0).then(|| at - 1), (column + 1 < self.width).then_some(at + 1), at.checked_sub(self.width), Some(at + self.width)];
                for next in beside.into_iter().flatten().filter(|&n| n < self.dark.len()) {
                    if self.dark[next] && region[next] == NONE {
                        region[next] = this;
                        waiting.push(next);
                    }
                }
            }
        }
        (region, sizes)
    }
}

/// Whether five runs, given by where each begins and the last one ends, are about 1, 1, 3, 1 and 1.
fn has_mark_proportions(edges: &[usize]) -> bool {
    let lengths: Vec<usize> = edges.windows(2).map(|e| e[1] - e[0]).collect();
    let unit = (lengths[0] + lengths[1] + lengths[3] + lengths[4]) / 4;
    let slack = unit * 3 / 4;
    lengths.iter().zip([1, 1, 3, 1, 1]).all(|(length, share)| length.abs_diff(share * unit) <= slack)
}

/// Phones also open an address without "https://", so that counts too.
fn site(text: &str) -> Option<String> {
    let text = text.trim();
    let url = Url::parse(text).ok().filter(|url| web_host(url).is_some());
    url.as_ref().and_then(web_host).or_else(|| crate::phishing::site_in(text))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::{GrayImage, Luma, LumaA, Rgb, RgbImage};
    use std::time::{Duration, Instant};

    /// A QR code for `https://evil.example/login?id=1`, made by another program
    /// (qrcode-generator 2.0.4), so that reading isn't tested against itself. One character is one square.
    const CODE: &[&str] = &[
        "#######....##.#..###..#######",
        "#.....#.....#...#.#...#.....#",
        "#.###.#...###.##.#..#.#.###.#",
        "#.###.#...#.##..#.#...#.###.#",
        "#.###.#..####.....#...#.###.#",
        "#.....#.#.#....#####..#.....#",
        "#######.#.#.#.#.#.#.#.#######",
        ".........#...#.######........",
        "#..#.##.###...#.#..#.#.#.....",
        ".#####.##..#.#.##....###.#..#",
        "..##..######.###..##.##.####.",
        ".#.......##.##..#.##.####.##.",
        "##.#.###......##.#..###..#.##",
        "##.....#.#..#####..###.......",
        "#..#.###...####......##.#####",
        "#.##...#..##...#.#.##..###.#.",
        "...##.###..###...##.##.....#.",
        "..####..#.#..######...##.#..#",
        "#..#..######..####..#......##",
        "...##..#.#....#..##..##....##",
        "#...#.#..#.....##...#####.#..",
        "........#...#.##....#...#.###",
        "#######....##...#.#.#.#.#..#.",
        "#.....#.##..#.##..#.#...###.#",
        "#.###.#...#.#....#..#####..#.",
        "#.###.#.#..##...##.#..#.###.#",
        "#.###.#..........#.##...###.#",
        "#.....#.......####.###.....#.",
        "#######.#.##.######.##.###.#.",
    ];
    const SQUARE: u32 = 6;

    fn is_dark(x: u32, y: u32) -> bool {
        // Four empty squares on each side, as the standard asks.
        let (Some(column), Some(row)) = ((x / SQUARE).checked_sub(4), (y / SQUARE).checked_sub(4)) else { return false };
        CODE.get(row as usize).and_then(|l| l.as_bytes().get(column as usize)) == Some(&b'#')
    }
    fn side() -> u32 {
        (CODE.len() as u32 + 8) * SQUARE
    }
    fn saved(picture: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        picture.into().write_to(&mut out, format).unwrap();
        out.into_inner()
    }
    pub(crate) fn code_as_png() -> Vec<u8> {
        saved(GrayImage::from_fn(side(), side(), |x, y| Luma([if is_dark(x, y) { 0 } else { 255 }])), ImageFormat::Png)
    }
    fn picture(size: usize) -> Picture {
        Picture { id: "p".into(), size }
    }

    #[test]
    fn a_code_is_read_however_it_is_drawn() {
        let expected = Some(vec!["evil.example".to_string()]);
        assert_eq!(sites(&code_as_png()), expected);
        let color = RgbImage::from_fn(side(), side(), |x, y| if is_dark(x, y) { Rgb([20, 30, 90]) } else { Rgb([250, 240, 200]) });
        assert_eq!(sites(&saved(color.clone(), ImageFormat::Jpeg)), expected);
        assert_eq!(sites(&saved(DynamicImage::from(color).to_rgba8(), ImageFormat::Gif)), expected);
        let inverted = GrayImage::from_fn(side(), side(), |x, y| Luma([if is_dark(x, y) { 255 } else { 0 }]));
        assert_eq!(sites(&saved(inverted, ImageFormat::WebP)), expected);
        // Black squares on nothing: black everywhere, unless what is see-through counts as white.
        let see_through = image::GrayAlphaImage::from_fn(side(), side(), |x, y| LumaA([0, if is_dark(x, y) { 255 } else { 0 }]));
        assert_eq!(sites(&saved(see_through, ImageFormat::Png)), expected);
        let large = image::imageops::resize(&GrayImage::from_fn(side(), side(), |x, y| Luma([if is_dark(x, y) { 0 } else { 255 }])), 3_000, 3_000, image::imageops::Nearest);
        assert_eq!(sites(&saved(large, ImageFormat::Png)), expected);
    }

    #[test]
    fn a_code_counts_only_if_it_opens_a_site() {
        for (text, expected) in [
            ("https://Evil.example/a?b=c", Some("evil.example")), ("HTTP://EVIL.EXAMPLE", Some("evil.example")), ("www.google.com/x", Some("www.google.com")),
            ("WIFI:S:Home;T:WPA;P:secret;;", None), ("123456789012", None), ("BEGIN:VCARD", None), ("", None),
        ] {
            assert_eq!(site(text).as_deref(), expected, "{text}");
        }
    }

    #[test]
    fn broken_and_oversized_pictures_are_left_out() {
        let good = code_as_png();
        for bad in [&b""[..], b"not a picture", &good[..good.len() / 2], b"<svg xmlns='http://www.w3.org/2000/svg'/>", b"BM\0\0\0\0"] {
            assert_eq!(sites(bad), None);
        }
        assert_eq!(sites(&vec![0; MAX_PICTURE_BYTES + 1]), None);
        // A small file that unpacks to a very large picture.
        let bomb = saved(GrayImage::new(MAX_SIDE + 1, 8_000), ImageFormat::Png);
        assert!(bomb.len() < MAX_PICTURE_BYTES, "small enough to be downloaded");
        assert_eq!(sites(&bomb), None);
    }

    #[test]
    fn damaged_files_never_stop_the_scan() {
        let good = code_as_png();
        for at in (0..good.len()).step_by(7) {
            let mut damaged = good.clone();
            damaged[at] ^= 0xff;
            let _ = sites(&damaged);
        }
    }

    #[test]
    fn a_picture_made_to_be_slow_is_still_quick() {
        let mut seed = 1u32;
        let noise = GrayImage::from_fn(READ_SIDE, READ_SIDE, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            Luma([(seed >> 24) as u8])
        });
        // Corner marks in rows and columns, where each lines up with many others, and no code.
        let marks = |across: u32, down: u32| {
            GrayImage::from_fn(READ_SIDE, READ_SIDE, |x, y| {
                let (x, y) = (x / 4, y / 4);
                let from_center = (x % 9).abs_diff(3).max((y % 9).abs_diff(3));
                Luma([if x / 9 < across && y / 9 < down && matches!(from_center, 0 | 1 | 3) { 0 } else { 255 }])
            })
        };
        let hardest = marks(6, MAX_MARKS as u32 / 6);
        for (what, hard, looked_at) in [("noise", noise, true), ("many", marks(33, 33), false), ("one too many", marks(5, 5), false), ("hardest", hardest, true)] {
            let started = Instant::now();
            assert_eq!(codes(&hard.into()).is_some(), looked_at, "{what}");
            assert!(started.elapsed() < Duration::from_secs(20), "{what}: {:?}", started.elapsed());
        }
    }

    #[test]
    fn corner_marks_are_counted_as_the_reader_sees_them() {
        let code = Bitmap::new(side() as usize, side() as usize, |x, y| is_dark(x as u32, y as u32));
        assert_eq!(code.corner_marks(), 3);
        assert_eq!(Bitmap::new(50, 50, |_, _| true).corner_marks(), 0);
        assert_eq!(Bitmap::new(1, 1, |_, _| true).corner_marks(), 0);
    }

    #[test]
    fn only_kinds_that_mail_programs_show_are_asked_for() {
        let kind = |kind: &str, name: &str| Picture::new(kind, name, "b1", 10).is_some();
        assert!(kind("image/png", "") && kind("IMAGE/JPEG", "x") && kind("application/octet-stream", "Scan me.PNG"));
        assert!(!kind("image/svg+xml", "a.svg") && !kind("application/pdf", "a.pdf") && !kind("", "png") && Picture::new("image/png", "", "", 1).is_none());
    }

    #[test]
    fn one_check_downloads_only_so_much() {
        let mut asked = 0;
        let mut all = Allowance::default();
        let mut read = |all: &mut Allowance, pictures: &[Picture]| all.read(pictures, |_| { asked += 1; Some(code_as_png()) });
        let codes = read(&mut all, &vec![picture(1_000); 5]);
        assert_eq!(codes, Codes { sites: vec!["evil.example".into()], complete: true });
        assert_eq!(all.count, Count { read: 3, left_out: 2 });
        assert!(read(&mut all, &[picture(MAX_PICTURE_BYTES + 1)]).complete, "it will be too large next time as well");
        for _ in 0..20 {
            read(&mut all, &[picture(MAX_PICTURE_BYTES)]);
        }
        assert!(!read(&mut all, &[picture(MAX_PICTURE_BYTES)]).complete);
        assert_eq!(asked, 3 + 14, "about 30 MB");
        assert!(!Allowance::default().read(&[picture(10)], |_| None).complete);
    }
}
