//! The app's own icons, drawn as lines on a field of 24 by 24. Windows' icon fonts are not on other
//! systems, and may not be taken along.
use eframe::egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Debug)]
#[rustfmt::skip]
pub enum Icon { Live, Movies, Series, Star, StarFull, Download, Settings, Search, Pause, Play, Stop, Previous, Next, Full, FullEnd, Volume, Mute, Subtitles, Guide, List, Covers, Down, Up, Left, Right, Sort, Back, Forward, Close, NextEpisode, Record, RecordOn, Again, Mini, Lock, LockOpen }

enum Part {
    Line(&'static [(f32, f32)]),
    Closed(&'static [(f32, f32)]),
    /// Every point must be in sight of the first pair, which is the middle.
    Full((f32, f32), &'static [(f32, f32)]),
    Box(f32, f32, f32, f32, f32),
    Circle(f32, f32, f32),
    Dot(f32, f32, f32),
}
use Part::*;

const STAR: &[(f32, f32)] = &[(12.0, 3.5), (14.6, 8.9), (20.5, 9.7), (16.2, 13.8), (17.2, 19.7), (12.0, 16.9), (6.8, 19.7), (7.8, 13.8), (3.5, 9.7), (9.4, 8.9)];
const HORN: &[(f32, f32)] = &[(4.0, 10.0), (4.0, 14.0), (7.5, 14.0), (12.0, 18.0), (12.0, 6.0), (7.5, 10.0)];

fn parts(icon: Icon) -> &'static [Part] {
    match icon {
        Icon::Live => &[Box(3.0, 5.0, 18.0, 12.0, 2.0), Line(&[(8.0, 21.0), (16.0, 21.0)])],
        Icon::Movies => &[Box(3.0, 4.0, 18.0, 16.0, 2.0), Line(&[(8.0, 4.0), (8.0, 20.0)]), Line(&[(16.0, 4.0), (16.0, 20.0)]), Line(&[(3.0, 9.3), (8.0, 9.3)]), Line(&[(3.0, 14.7), (8.0, 14.7)]), Line(&[(16.0, 9.3), (21.0, 9.3)]), Line(&[(16.0, 14.7), (21.0, 14.7)])],
        Icon::Series => &[Box(3.0, 9.0, 18.0, 11.0, 2.0), Line(&[(5.5, 6.0), (18.5, 6.0)]), Line(&[(8.0, 3.0), (16.0, 3.0)])],
        Icon::Star => &[Closed(STAR)],
        Icon::StarFull => &[Full((12.0, 12.0), STAR)],
        Icon::Download => &[Line(&[(12.0, 4.0), (12.0, 15.0)]), Line(&[(7.5, 11.0), (12.0, 15.5), (16.5, 11.0)]), Line(&[(5.0, 20.0), (19.0, 20.0)])],
        Icon::Settings => &[Line(&[(4.0, 7.0), (13.5, 7.0)]), Circle(16.0, 7.0, 2.5), Line(&[(18.5, 7.0), (20.0, 7.0)]), Line(&[(4.0, 17.0), (5.5, 17.0)]), Circle(8.0, 17.0, 2.5), Line(&[(10.5, 17.0), (20.0, 17.0)])],
        Icon::Search => &[Circle(11.0, 11.0, 6.5), Line(&[(16.0, 16.0), (20.5, 20.5)])],
        Icon::Pause => &[Line(&[(8.5, 5.0), (8.5, 19.0)]), Line(&[(15.5, 5.0), (15.5, 19.0)])],
        Icon::Play => &[Full((11.0, 12.0), &[(7.5, 5.5), (18.5, 12.0), (7.5, 18.5)])],
        Icon::Stop => &[Box(6.0, 6.0, 12.0, 12.0, 1.5)],
        Icon::Previous => &[Closed(&[(18.0, 6.0), (10.0, 12.0), (18.0, 18.0)]), Line(&[(6.0, 6.0), (6.0, 18.0)])],
        Icon::Next => &[Closed(&[(6.0, 6.0), (14.0, 12.0), (6.0, 18.0)]), Line(&[(18.0, 6.0), (18.0, 18.0)])],
        Icon::NextEpisode => &[Line(&[(4.0, 7.0), (12.0, 7.0)]), Line(&[(4.0, 12.0), (10.0, 12.0)]), Line(&[(4.0, 17.0), (12.0, 17.0)]), Closed(&[(14.5, 8.0), (20.0, 12.0), (14.5, 16.0)])],
        Icon::Full => &[Line(&[(4.0, 9.0), (4.0, 4.0), (9.0, 4.0)]), Line(&[(20.0, 9.0), (20.0, 4.0), (15.0, 4.0)]), Line(&[(4.0, 15.0), (4.0, 20.0), (9.0, 20.0)]), Line(&[(20.0, 15.0), (20.0, 20.0), (15.0, 20.0)])],
        Icon::FullEnd => &[Line(&[(9.0, 4.0), (9.0, 9.0), (4.0, 9.0)]), Line(&[(15.0, 4.0), (15.0, 9.0), (20.0, 9.0)]), Line(&[(9.0, 20.0), (9.0, 15.0), (4.0, 15.0)]), Line(&[(15.0, 20.0), (15.0, 15.0), (20.0, 15.0)])],
        Icon::Volume => &[Closed(HORN), Line(&[(15.5, 9.5), (16.6, 12.0), (15.5, 14.5)]), Line(&[(18.0, 7.0), (19.6, 9.2), (20.1, 12.0), (19.6, 14.8), (18.0, 17.0)])],
        Icon::Mute => &[Closed(HORN), Line(&[(15.5, 9.5), (20.5, 14.5)]), Line(&[(20.5, 9.5), (15.5, 14.5)])],
        Icon::Subtitles => &[Box(3.0, 5.0, 18.0, 14.0, 2.0), Line(&[(7.0, 14.5), (12.0, 14.5)]), Line(&[(15.0, 14.5), (17.0, 14.5)])],
        Icon::Guide => &[Box(3.0, 4.5, 10.0, 6.0, 1.0), Box(15.5, 4.5, 5.5, 6.0, 1.0), Box(3.0, 13.5, 5.5, 6.0, 1.0), Box(11.0, 13.5, 10.0, 6.0, 1.0)],
        Icon::List => &[Line(&[(4.0, 6.0), (20.0, 6.0)]), Line(&[(4.0, 12.0), (20.0, 12.0)]), Line(&[(4.0, 18.0), (20.0, 18.0)])],
        Icon::Covers => &[Box(4.0, 4.0, 6.5, 6.5, 1.0), Box(13.5, 4.0, 6.5, 6.5, 1.0), Box(4.0, 13.5, 6.5, 6.5, 1.0), Box(13.5, 13.5, 6.5, 6.5, 1.0)],
        Icon::Down => &[Line(&[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)])],
        Icon::Up => &[Line(&[(7.0, 14.0), (12.0, 9.0), (17.0, 14.0)])],
        Icon::Left => &[Line(&[(14.0, 7.0), (9.0, 12.0), (14.0, 17.0)])],
        Icon::Right => &[Line(&[(10.0, 7.0), (15.0, 12.0), (10.0, 17.0)])],
        Icon::Sort => &[Line(&[(7.0, 5.0), (7.0, 19.0)]), Line(&[(4.0, 16.0), (7.0, 19.0), (10.0, 16.0)]), Line(&[(14.0, 7.0), (20.0, 7.0)]), Line(&[(14.0, 12.0), (18.0, 12.0)]), Line(&[(14.0, 17.0), (16.0, 17.0)])],
        Icon::Back => &[Line(&[(11.0, 6.0), (5.0, 12.0), (11.0, 18.0)]), Line(&[(19.0, 6.0), (13.0, 12.0), (19.0, 18.0)])],
        Icon::Forward => &[Line(&[(13.0, 6.0), (19.0, 12.0), (13.0, 18.0)]), Line(&[(5.0, 6.0), (11.0, 12.0), (5.0, 18.0)])],
        Icon::Record => &[Circle(12.0, 12.0, 7.5), Dot(12.0, 12.0, 3.5)],
        Icon::RecordOn => &[Circle(12.0, 12.0, 8.5), Dot(12.0, 12.0, 6.0)],
        Icon::Again => &[Line(&[(4.0, 12.0), (4.4, 9.5), (5.5, 7.3), (7.3, 5.5), (9.5, 4.4), (12.0, 4.0), (14.5, 4.4), (16.7, 5.5), (18.5, 7.3), (19.6, 9.5), (20.0, 12.0), (19.6, 14.5), (18.5, 16.7), (16.7, 18.5), (14.5, 19.6), (12.0, 20.0), (9.5, 19.6), (7.3, 18.5), (5.5, 16.7)]), Line(&[(1.5, 9.5), (4.0, 12.5), (6.8, 9.8)]), Line(&[(12.0, 7.5), (12.0, 12.0), (15.0, 14.0)])],
        Icon::Mini => &[Line(&[(11.0, 19.0), (4.0, 19.0), (4.0, 5.0), (20.0, 5.0), (20.0, 10.0)]), Box(13.5, 13.0, 7.5, 6.0, 1.0)],
        // Open, the shackle stands beside the lock: that can be told apart also when it is small.
        Icon::Lock => &[Box(5.0, 11.0, 14.0, 9.5, 2.0), Line(&[(8.0, 11.0), (8.0, 8.0), (8.5, 6.0), (10.0, 4.5), (12.0, 4.0), (14.0, 4.5), (15.5, 6.0), (16.0, 8.0), (16.0, 11.0)])],
        Icon::LockOpen => &[Box(2.0, 11.0, 14.0, 9.5, 2.0), Line(&[(13.0, 11.0), (13.0, 8.0), (13.5, 6.0), (15.0, 4.5), (17.0, 4.0), (19.0, 4.5), (20.5, 6.0), (21.0, 8.0), (21.0, 10.0)])],
        Icon::Close => &[Line(&[(6.5, 6.5), (17.5, 17.5)]), Line(&[(17.5, 6.5), (6.5, 17.5)])],
    }
}

pub fn paint(p: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let k = rect.width() / 24.0;
    let at = |(x, y): (f32, f32)| -> Pos2 { rect.min + vec2(x * k, y * k) };
    let stroke = Stroke::new((1.75 * k).max(1.2), color);
    for part in parts(icon) {
        match part {
            Line(points) => drop(p.add(Shape::line(points.iter().map(|q| at(*q)).collect(), stroke))),
            Closed(points) => drop(p.add(Shape::closed_line(points.iter().map(|q| at(*q)).collect(), stroke))),
            Full(middle, points) => {
                let mut mesh = Mesh::default();
                mesh.colored_vertex(at(*middle), color);
                points.iter().for_each(|q| mesh.colored_vertex(at(*q), color));
                let n = points.len() as u32;
                (0..n).for_each(|i| mesh.add_triangle(0, i + 1, (i + 1) % n + 1));
                p.add(mesh);
                // Its edge is smoothed, which that of a mesh is not.
                p.add(Shape::closed_line(points.iter().map(|q| at(*q)).collect(), Stroke::new((1.2 * k).max(1.0), color)));
            }
            Box(x, y, w, h, r) => drop(p.rect_stroke(Rect::from_min_size(at((*x, *y)), vec2(w * k, h * k)), CornerRadius::same((r * k).round() as u8), stroke, StrokeKind::Middle)),
            Dot(x, y, r) => drop(p.circle_filled(pos2(rect.left() + x * k, rect.top() + y * k), r * k, color)),
            Circle(x, y, r) => drop(p.circle_stroke(pos2(rect.left() + x * k, rect.top() + y * k), r * k, stroke)),
        }
    }
}
