use std::path::{Path, PathBuf};

use crate::jobs::{ExportPcb3d, JobBase};
use crate::pcb::board::Board;
use crate::pcb::export::step::collect::build_board_3d_shapes;
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::model3d::cache::ModelCache;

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

#[test]
fn extruded_bodies_are_kept_and_exported_as_kicad_11_does() {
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

    let mut turned = board.footprints.iter().find(|footprint| footprint.reference() == "U2").expect("a footprint on the back").clone();
    flip_footprint(&board, &mut turned);
    board.footprints = [turned].into_iter().map(Into::into).collect();
    assert!(crate::pcb::write_board(&board).contains("(layer \"F.Fab\")\n\t\t\t(material metal)"));
    let [one] = exported(&board)[..] else { panic!("one body") };
    assert!((one[2] - 1.545).abs() < 1e-6 && (one[5] - 3.045).abs() < 1e-6, "{one:?}");
}
