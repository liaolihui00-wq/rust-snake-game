//! Terminal Snake, written in Rust.
//!
//! All rules live in `game.rs`; this file only handles the terminal:
//! raw-mode keyboard input via crossterm, and drawing the board with
//! ANSI escape codes. Works on Linux, macOS and Windows.

mod game;

use std::io::{self, Write};
use std::time::{Duration, Instant};

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::{execute, queue};

use game::{Direction, Game, Point, Status};

const BOARD_WIDTH: i32 = 28;
const BOARD_HEIGHT: i32 = 18;

fn main() -> io::Result<()> {
    let mut stdout = io::stdout();
    enable_raw_mode()?;
    execute!(stdout, EnterAlternateScreen, Hide)?;

    // Whatever happens in the game loop, restore the terminal before
    // returning so the user's shell is never left in raw mode.
    let result = run(&mut stdout);

    let _ = execute!(stdout, Show, LeaveAlternateScreen);
    let _ = disable_raw_mode();
    result
}

fn run(stdout: &mut impl Write) -> io::Result<()> {
    let mut game = Game::new(BOARD_WIDTH, BOARD_HEIGHT);
    let mut next_tick = Instant::now() + game.tick_interval();

    loop {
        draw(stdout, &game)?;

        let timeout = next_tick.saturating_duration_since(Instant::now());
        if event::poll(timeout)? {
            if let Event::Key(key) = event::read()? {
                // Windows terminals also report key releases; ignore them.
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && key.code == KeyCode::Char('c')
                {
                    return Ok(());
                }
                match key.code {
                    KeyCode::Esc => return Ok(()),
                    KeyCode::Up | KeyCode::Char('w') | KeyCode::Char('W') | KeyCode::Char('8') => {
                        game.queue_direction(Direction::Up)
                    }
                    KeyCode::Down | KeyCode::Char('s') | KeyCode::Char('S') | KeyCode::Char('x') | KeyCode::Char('X') | KeyCode::Char('2') => {
                        game.queue_direction(Direction::Down)
                    }
                    KeyCode::Left | KeyCode::Char('a') | KeyCode::Char('A') | KeyCode::Char('4') => {
                        game.queue_direction(Direction::Left)
                    }
                    KeyCode::Right | KeyCode::Char('d') | KeyCode::Char('D') | KeyCode::Char('6') => {
                        game.queue_direction(Direction::Right)
                    }
                    KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Char('7') => {
                        game.queue_direction(Direction::UpLeft)
                    }
                    KeyCode::Char('e') | KeyCode::Char('E') | KeyCode::Char('9') => {
                        game.queue_direction(Direction::UpRight)
                    }
                    KeyCode::Char('z') | KeyCode::Char('Z') | KeyCode::Char('1') => {
                        game.queue_direction(Direction::DownLeft)
                    }
                    KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Char('3') => {
                        game.queue_direction(Direction::DownRight)
                    }
                    KeyCode::Char(' ') | KeyCode::Char('p') | KeyCode::Char('P') => {
                        game.toggle_pause()
                    }
                    KeyCode::Char('r') | KeyCode::Char('R') | KeyCode::Enter => {
                        if matches!(game.status(), Status::GameOver | Status::Won) {
                            game = Game::new(BOARD_WIDTH, BOARD_HEIGHT);
                            next_tick = Instant::now() + game.tick_interval();
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }

        // No key arrived before the deadline: advance one step.
        if game.status() == Status::Running {
            game.tick();
        }
        next_tick = Instant::now() + game.tick_interval();
        // Avoid a busy spin while paused or finished.
        if game.status() != Status::Running {
            next_tick = Instant::now() + Duration::from_millis(100);
        }
    }
}

/// Render one frame. The whole board is built into a single string and
/// written in one go, which keeps flicker to a minimum.
fn draw(stdout: &mut impl Write, game: &Game) -> io::Result<()> {
    let mut frame = String::new();
    frame.push_str(&format!(
        "\x1b[1m🐍 Rust 贪吃蛇\x1b[0m   分数: {}   长度: {}\r\n",
        game.score(),
        game.snake().len()
    ));

    let horizontal = "═".repeat((game.width() * 2) as usize);
    frame.push_str(&format!("╔{horizontal}╗\r\n"));

    let head = game.snake().front().copied();
    for y in 0..game.height() {
        frame.push('║');
        for x in 0..game.width() {
            let cell = Point::new(x, y);
            if Some(cell) == head {
                frame.push_str("\x1b[1;32m◉ \x1b[0m"); // head, bold green
            } else if game.snake().contains(&cell) {
                frame.push_str("\x1b[32m● \x1b[0m"); // body, green
            } else if cell == game.food() {
                frame.push_str("\x1b[1;31m★ \x1b[0m"); // food, bold red
            } else {
                frame.push_str("\x1b[2m· \x1b[0m"); // empty, dim dot
            }
        }
        frame.push_str("║\r\n");
    }
    frame.push_str(&format!("╚{horizontal}╝\r\n"));

    match game.status() {
        Status::Running => {
            frame.push_str("八方向按键(QWE/ASD/ZXC/小键盘) · 空格暂停 · Esc 退出\r\n");
        }
        Status::Paused => {
            frame.push_str("\x1b[1;33m⏸ 已暂停\x1b[0m · 空格继续 · Esc 退出\r\n");
        }
        Status::GameOver => {
            frame.push_str(&format!(
                "\x1b[1;31m💀 游戏结束!\x1b[0m 最终分数: {} · 按 R 重新开始 · Esc 退出\r\n",
                game.score()
            ));
        }
        Status::Won => {
            frame.push_str(&format!(
                "\x1b[1;32m🏆 你把整个棋盘都吃满了!\x1b[0m 分数: {} · 按 R 重新开始 · Esc 退出\r\n",
                game.score()
            ));
        }
    }

    queue!(stdout, MoveTo(0, 0))?;
    stdout.write_all(frame.as_bytes())?;
    stdout.flush()
}
