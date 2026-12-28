//! A code in one of this repository's pictures leads to the project's page.
//! Somebody scans it: a link that pairs would open their app with an error, or
//! let them into somebody's machine.

use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::thread;

use image::{DynamicImage, GrayImage, Luma, imageops};
use mphant_protocol::login::{Address, InvalidLink, Invitation};
use qrcode::QrCode;

/// Pixels a module of a drawn code gets.
const MODULE: u32 = 4;

/// What our own apps take for a link, and whatever opens them.
fn is_ours(text: &str) -> bool {
    let text = text.trim();
    text.to_ascii_lowercase().starts_with("mphant:")
        || !matches!(text.parse::<Invitation>(), Err(InvalidLink::Unknown))
}

/// What the codes in a picture hold, as a scanner reads them: light on dark, too.
fn codes(picture: GrayImage) -> Vec<String> {
    let mut inverted = picture.clone();
    imageops::invert(&mut inverted);
    [picture, inverted]
        .into_iter()
        .flat_map(|picture| {
            let (width, height) = picture.dimensions();
            let mut seen = rqrr::PreparedImage::prepare_from_greyscale(
                width as usize,
                height as usize,
                |x, y| picture.get_pixel(x as u32, y as u32).0[0],
            );
            let read: Vec<_> = seen
                .detect_grids()
                .iter()
                .map(|grid| grid.decode())
                .collect();
            read.into_iter().filter_map(|code| Some(code.ok()?.1))
        })
        .collect()
}

/// The codes drawn in a page or an SVG as `design/app` has them: one path of rows, in a box of as many units as the
/// code has modules.
fn drawn(page: &str) -> Vec<GrayImage> {
    page.split("<svg")
        .skip(1)
        .filter_map(|svg| {
            let svg = svg.split("</svg>").next()?;
            if !svg.contains("shape-rendering=\"crispEdges\"") {
                return None;
            }
            let side: u32 = between(svg, "viewBox=\"0 0 ", " ")?.parse().ok()?;
            let mut code = GrayImage::from_pixel(side + 8, side + 8, Luma([255]));
            for run in between(svg, " d=\"M", "\"")?.split('M') {
                let (at, rest) = run.split_once('h').expect("a run of modules");
                let (x, y) = at.split_once(' ').expect("a place");
                let long = rest.split('v').next().expect("a length");
                let [x, y, long] = [x, y, long].map(|n| n.parse::<u32>().expect("a number"));
                for x in x..x + long {
                    code.put_pixel(x + 4, y + 4, Luma([0]));
                }
            }
            let side = (side + 8) * MODULE;
            Some(imageops::resize(&code, side, side, imageops::Nearest))
        })
        .collect()
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    text.split_once(start)?.1.split(end).next()
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// Every code in the pictures below a folder: where it is, and what it holds.
fn read(folder: &Path) -> Vec<(PathBuf, String)> {
    let look = |path: PathBuf| {
        let pictures = match path.extension().and_then(|kind| kind.to_str()) {
            Some("webp" | "png" | "jpg" | "jpeg") => vec![image::open(&path).unwrap().into_luma8()],
            Some("html" | "svg") => drawn(&fs::read_to_string(&path).unwrap()),
            _ => return Vec::new(),
        };
        let held = pictures.into_iter().flat_map(codes);
        held.map(|code| (path.clone(), code)).collect()
    };
    // Each is a second's work.
    thread::scope(|scope| {
        let looks: Vec<_> = files(folder)
            .into_iter()
            .map(|path| scope.spawn(move || look(path)))
            .collect();
        looks
            .into_iter()
            .flat_map(|one| one.join().unwrap())
            .collect()
    })
}

#[test]
fn no_picture_has_a_code_that_our_apps_take() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found: Vec<_> = ["docs", "site", "design"]
        .iter()
        .flat_map(|folder| read(&repository.join(folder)))
        .collect();
    let ours: Vec<_> = found.iter().filter(|(_, code)| is_ours(code)).collect();
    assert!(ours.is_empty(), "these would open Miniphant: {ours:#?}");
    // Else nothing was read, and nothing was checked.
    for name in ["connect-light.webp", "connect-dark.webp", "code.html"] {
        assert!(
            found.iter().any(|(path, _)| path.ends_with(name)),
            "the code in {name} cannot be read: {found:#?}"
        );
    }
}

/// The code of a link that pairs, as a page draws it and as a window shows it.
#[test]
fn a_code_that_pairs_is_found_in_a_page_and_in_a_window() {
    let link = Invitation {
        fingerprint: [7; 32],
        ticket: [9; 16],
        address: Address {
            port: 4748,
            name: Some("studio.local".into()),
            ips: vec![Ipv4Addr::new(192, 168, 1, 20).into()],
        },
        share: Some([5; 32]),
    }
    .to_string();
    let code = QrCode::new(&link).unwrap();
    let side = code.width() as u32;
    let modules = code.to_colors();

    let runs: String = (0..side * side)
        .filter(|at| modules[*at as usize] == qrcode::Color::Dark)
        .map(|at| format!("M{} {}h1v1h-1z", at % side, at / side))
        .collect();
    let page = format!(
        "<p><svg viewBox=\"0 0 {side} {side}\" shape-rendering=\"crispEdges\"><path d=\"{runs}\"/></svg></p>"
    );
    let folder = std::env::temp_dir().join(format!("mphant-pictures-{}", std::process::id()));
    fs::create_dir_all(folder.join("deep")).unwrap();
    fs::write(folder.join("deep/page.html"), page).unwrap();

    // Under the dark that lies over a window, in both themes.
    for (name, ground, light, dark) in [
        ("light", 190, 255, 0),
        ("dark", 12, 255, 0),
        ("inverted", 20, 0, 255),
    ] {
        let mut window = GrayImage::from_pixel(1200, 800, Luma([ground]));
        for y in 0..(side + 8) * MODULE {
            for x in 0..(side + 8) * MODULE {
                let (column, row) = (x / MODULE, y / MODULE);
                let inside = (4..side + 4).contains(&column) && (4..side + 4).contains(&row);
                let is_dark = inside
                    && modules[((row - 4) * side + column - 4) as usize] == qrcode::Color::Dark;
                window.put_pixel(400 + x, 200 + y, Luma([if is_dark { dark } else { light }]));
            }
        }
        DynamicImage::ImageLuma8(window)
            .into_rgb8()
            .save(folder.join(format!("{name}.webp")))
            .unwrap();
    }
    let mut found = read(&folder);
    fs::remove_dir_all(&folder).unwrap();
    found.sort();
    let names: Vec<_> = found
        .iter()
        .map(|(path, _)| path.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["dark.webp", "page.html", "inverted.webp", "light.webp"]
    );
    assert!(
        found.iter().all(|(_, code)| *code == link && is_ours(code)),
        "{found:#?}"
    );
    assert!(is_ours("mphant://studio:4747/old") && is_ours(" MPHANT:x"));
    assert!(!is_ours("https://github.com/shohei81/miniphant"));
}
