use warp_terminal::model::grid::grid_handler::GridMemDiag;

use super::*;

fn grid(rows: usize, scrollback: usize, active: usize) -> GridMemDiag {
    GridMemDiag {
        rows,
        scrollback_bytes: scrollback,
        active_grid_bytes: active,
        hyperlink_bytes: 10,
        secrets: 1,
    }
}

#[test]
fn test_pane_mem_diag_sums_blocks_and_alt_screen() {
    let blocks = vec![
        (grid(50_000, 16_000_000, 300_000), grid(3, 0, 1_000)),
        (grid(10, 500, 3_000), grid(2, 0, 800)),
    ];
    let pane = PaneMemDiag::from_grids(blocks, grid(0, 0, 350_000), 2);

    assert_eq!(pane.blocks, 2);
    assert_eq!(pane.output.rows, 50_010);
    assert_eq!(pane.output.scrollback_bytes, 16_000_500);
    assert_eq!(pane.all_grids.rows, 50_015);
    assert_eq!(pane.all_grids.active_grid_bytes, 300_000 + 1_000 + 3_000 + 800 + 350_000);
    assert_eq!(pane.all_grids.hyperlink_bytes, 50);
    assert_eq!(pane.all_grids.secrets, 5);
    assert_eq!(
        pane.total_bytes(),
        16_000_500 + 654_800 + 50,
        "total = scrollback + active grids + hyperlink tables"
    );

    let line = format_line(1_700_000_000, "tick", 7, &pane, 6_000_000_000, 42);
    assert!(line.starts_with("1700000000 tick pane=7 blocks=2 rows=50015 output_rows=50010 "));
    assert!(line.contains(" output_bytes=16303500 "));
    assert!(line.ends_with(" pane_total_bytes=16655350 private_bytes=6000000000 us=42"));
}

#[test]
fn test_empty_pane_is_zero() {
    let pane = PaneMemDiag::from_grids(Vec::new(), GridMemDiag::default(), 0);
    assert_eq!(pane, PaneMemDiag::default());
    assert_eq!(pane.total_bytes(), 0);
}
