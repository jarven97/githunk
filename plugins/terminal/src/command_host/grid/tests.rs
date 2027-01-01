use super::*;

fn default_prompt<'a>(input: &'a str, cursor: usize) -> PromptRenderState<'a> {
    PromptRenderState {
        prompt: "repo $",
        prompt_error: false,
        input,
        cursor_chars: cursor,
        running_command: None,
    }
}

#[test]
fn parses_ansi_sgr_colors_and_styles_into_grid_cells() {
    let mut grid = CommandTerminalGrid::new(40, 10);
    grid.push_ansi_block(
        OutputTone::Stdout,
        "\x1b[1;31mERR\x1b[0m \x1b[38;2;10;20;30mRGB\x1b[0m \x1b[4mUL\x1b[0m",
    );
    let snap = grid.render_snapshot(40, 10, *ThemeColor::dark(), &default_prompt("", 0));
    let row = &snap.grid_rows[0];
    assert_eq!(row[0].c, 'E');
    assert!(row[0].bold);
    assert_eq!(row[4].c, 'R');
    assert_eq!(row[4].fg, rgb_to_hsla(10, 20, 30));
    assert_eq!(row[8].c, 'U');
    assert!(row[8].has_underline());
}

#[test]
fn wraps_long_lines_and_tracks_scrollback_offset() {
    let mut grid = CommandTerminalGrid::new(10, 3);
    for i in 0..6 {
        grid.push_plain_line(OutputTone::Stdout, &format!("line-{i}"));
    }
    let prompt = default_prompt("", 0);
    let snap = grid.render_snapshot(10, 3, *ThemeColor::dark(), &prompt);
    assert_eq!(snap.history_size, 4);
    assert_eq!(snap.display_offset, 0);

    assert!(grid.scroll_display_delta(2));
    let scrolled = grid.render_snapshot(10, 3, *ThemeColor::dark(), &prompt);
    assert_eq!(scrolled.display_offset, 2);
    let first_line: String = scrolled.grid_rows[0].iter().map(|c| c.c).collect();
    assert!(first_line.starts_with("line-2"));
}

#[test]
fn supports_selection_and_copy_across_lines() {
    let mut grid = CommandTerminalGrid::new(20, 5);
    grid.push_plain_line(OutputTone::Stdout, "hello world");
    grid.push_plain_line(OutputTone::Stdout, "second line");
    let prompt = default_prompt("", 0);
    let _ = grid.render_snapshot(20, 5, *ThemeColor::dark(), &prompt);

    assert!(grid.update_selection(
        VisualPoint { line: 0, col: 6 },
        VisualPoint { line: 1, col: 5 },
    ));
    assert_eq!(
        grid.selected_text(&prompt).as_deref(),
        Some("world\nsecond")
    );

    assert!(grid.select_all(&prompt));
    let all = grid.selected_text(&prompt).expect("select all text");
    assert!(all.contains("hello world"));
    assert!(all.contains("second line"));
    assert!(all.contains("repo $"));
}

#[test]
fn places_cursor_on_live_prompt_and_handles_wide_chars() {
    let mut grid = CommandTerminalGrid::new(30, 5);
    let prompt = default_prompt("你好", 1);
    let snap = grid.render_snapshot(30, 5, *ThemeColor::dark(), &prompt);
    let cursor = snap.cursor.expect("cursor present");
    assert_eq!(cursor.row, 0);
    assert_eq!(cursor.col, 9);
    assert!(snap.grid_rows[0][7].wide);
    assert!(snap.grid_rows[0][8].spacer);
}
