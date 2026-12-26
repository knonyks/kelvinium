use std::path::{Path, PathBuf};

use crate::jobs::{ExportPcb3d, JobBase};
use crate::pcb::board::Board;
use crate::pcb::export::step::collect::build_board_3d_shapes;
use crate::pcb::extruded_body::with_bodies_as_models;
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::model3d::cache::ModelCache;
use crate::pcb::model3d::placement::model_instances;

const TOLERANCE_MM: f64 = 0.02;

fn data(name: &str) -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11").join(name);
    std::fs::read_to_string(file).expect("the reference file").replace('\r', "")
}

fn exported(board: &Board) -> Vec<[f64; 9]> {
    let (board, connectivity) = crate::pcb::export::vrml::loaded_board(board, None);
    let job = ExportPcb3d { base: JobBase::new(false), export_components: true, include_unspecified: true, ..Default::default() };
    let mut cache = ModelCache::new(None, Path::new(""));
    let built = build_board_3d_shapes(&board, &connectivity, &job, "b", &mut cache, false).expect("the bodies build");
    let mut found = Vec::new();
    for body in built.bodies.iter().filter(|body| body.label == "Component") {
        for solid in &body.solids {
            let bounds = solid.polygons.bbox(0);
            let mm = |value: i32| f64::from(value) / 1e6;
            let [red, green, blue, _] = body.material.color.map(|value| f64::from(1.055 * value.powf(1.0 / 2.4) - 0.055));
            found.push([mm(bounds.left()), -mm(bounds.bottom()), solid.z, mm(bounds.right()), -mm(bounds.top()), solid.z + solid.thickness, red, green, blue]);
        }
    }
    found.sort_by(|a, b| a.partial_cmp(b).expect("numbers"));
    found
}

fn union(rows: &[[f64; 9]], xs: std::ops::Range<f64>) -> [f64; 6] {
    let rows = rows.iter().filter(|row| xs.contains(&row[0]));
    rows.fold([f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN], |all, row| std::array::from_fn(|at| if at < 3 { all[at].min(row[at]) } else { all[at].max(row[at]) }))
}

#[test]
fn extruded_bodies_are_kept_and_exported_as_kicad_11_does_and_the_3d_view_shows_them_at_the_same_place() {
    let source = data("extruded_body.kicad_pcb");
    let mut board = crate::pcb::parse_board(&source).expect("the board parses");
    assert!(board.unread().is_empty());
    let blocks = |text: &str| text.split("(type extruded)").skip(1).map(|rest| rest.split("\n\t\t)").next().unwrap_or_default().to_owned()).collect::<Vec<_>>();
    assert_eq!(blocks(&source).len(), 6);
    assert_eq!(blocks(&crate::pcb::write_board(&board)), blocks(&source));

    let expected: Vec<Vec<f64>> = data("extruded_body-rc1.txt").lines().map(|line| line.split(' ').map(|value| value.parse().expect("a number")).collect()).collect();
    let found = exported(&board);
    assert_eq!(found.len(), expected.len(), "{found:.3?}");
    for (found, expected) in found.iter().zip(&expected) {
        assert!(found.iter().zip(expected).all(|(a, b)| (a - b).abs() < TOLERANCE_MM), "{found:.3?} is not {expected:.3?}");
    }

    let shown = with_bodies_as_models(&board).expect("a board with bodies");
    let instances = model_instances(&shown, (0.0, 0.0));
    assert_eq!(instances.iter().map(|model| model.reference.as_str()).collect::<Vec<_>>(), ["U1", "J1", "X1", "U2", "J2"]);
    assert!((instances[0].opacity - 0.5).abs() < 0.01);
    for (model, (xs, front)) in instances.iter().zip([(10.0..18.0, true), (50.0..70.0, true), (38.5..45.0, true), (30.0..38.0, false), (18.0..24.0, false)]) {
        let file = &shown.footprints[model.footprint].embedded_files[model.filename.trim_start_matches("kicad-embed://")];
        let (step, _) = crate::import::common::embedded_files::decompress_and_decode(&file.compressed_encoded_data, &file.data_hash, false).expect("the model unpacks");
        let scene = crate::pcb::model3d::step::load_text(&String::from_utf8(step).expect("a STEP file is text")).expect("the model loads");
        let [x, y, z] = model.rotation_axis;
        let length = (x * x + y * y + z * z).sqrt();
        let axis = [x / length, y / length, z / length];
        let (sin, cos) = model.rotation_angle.sin_cos();
        let mut span = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
        for point in scene.coords.iter().flatten() {
            let along: f64 = (0..3).map(|at| axis[at] * point[at]).sum();
            for at in 0..3 {
                let cross = axis[(at + 1) % 3] * point[(at + 2) % 3] - axis[(at + 2) % 3] * point[(at + 1) % 3];
                let value = point[at] * cos + cross * sin + axis[at] * along * (1.0 - cos) + model.translation[at];
                span[at] = span[at].min(value);
                span[at + 3] = span[at + 3].max(value);
            }
        }
        let mut wanted = union(&found, xs);
        for at in [2, 5] {
            wanted[at] += if front { 0.8 - 1.545 } else { 0.035 - 0.8 };
        }
        assert!(span.iter().zip(&wanted).all(|(a, b)| (a - b).abs() < 0.06), "{}: {span:.3?} is not {wanted:.3?}", model.reference);
    }

    let mut turned = board.footprints.iter().find(|footprint| footprint.reference() == "U2").expect("a footprint on the back").clone();
    flip_footprint(&board, &mut turned);
    board.footprints = [turned].into_iter().map(Into::into).collect();
    assert!(crate::pcb::write_board(&board).contains("(layer \"F.Fab\")\n\t\t\t(material metal)"));
    let [one] = exported(&board)[..] else { panic!("one body") };
    assert!((one[2] - 1.545).abs() < 1e-6 && (one[5] - 3.045).abs() < 1e-6, "{one:?}");
}
