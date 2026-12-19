//! Pure game logic for Snake.
//!
//! This module knows nothing about terminals, keyboards or rendering,
//! which makes the rules easy to unit-test. `main.rs` only feeds it
//! direction changes and draws whatever state it reports.

use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A cell coordinate on the board. `(0, 0)` is the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
    UpLeft,
    UpRight,
    DownLeft,
    DownRight,
}

impl Direction {
    fn delta(self) -> (i32, i32) {
        match self {
            Direction::Up => (0, -1),
            Direction::Down => (0, 1),
            Direction::Left => (-1, 0),
            Direction::Right => (1, 0),
            Direction::UpLeft => (-1, -1),
            Direction::UpRight => (1, -1),
            Direction::DownLeft => (-1, 1),
            Direction::DownRight => (1, 1),
        }
    }

    fn opposite(self) -> Self {
        match self {
            Direction::Up => Direction::Down,
            Direction::Down => Direction::Up,
            Direction::Left => Direction::Right,
            Direction::Right => Direction::Left,
            Direction::UpLeft => Direction::DownRight,
            Direction::UpRight => Direction::DownLeft,
            Direction::DownLeft => Direction::UpRight,
            Direction::DownRight => Direction::UpLeft,
        }
    }

    fn is_cardinal(self) -> bool {
        matches!(self, Direction::Up | Direction::Down | Direction::Left | Direction::Right)
    }

    fn combine(a: Self, b: Self) -> Option<Self> {
        if !a.is_cardinal() || !b.is_cardinal() || a == b || a == b.opposite() {
            return None;
        }
        match (a, b) {
            (Direction::Up, Direction::Left) | (Direction::Left, Direction::Up) => Some(Direction::UpLeft),
            (Direction::Up, Direction::Right) | (Direction::Right, Direction::Up) => Some(Direction::UpRight),
            (Direction::Down, Direction::Left) | (Direction::Left, Direction::Down) => Some(Direction::DownLeft),
            (Direction::Down, Direction::Right) | (Direction::Right, Direction::Down) => Some(Direction::DownRight),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Paused,
    GameOver,
    /// The snake filled the whole board. Practically unreachable, but
    /// handling it avoids an infinite loop when spawning food.
    Won,
}

/// A tiny xorshift64* generator, so the game needs no `rand` dependency.
/// Good enough for placing food; not suitable for cryptography.
struct SimpleRng(u64);

impl SimpleRng {
    fn from_entropy() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Self::from_seed(nanos)
    }

    fn from_seed(seed: u64) -> Self {
        // xorshift must never start from zero.
        Self(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform-ish value in `0..n`. Panics if `n == 0`.
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

pub struct Game {
    width: i32,
    height: i32,
    /// Head is at the front, tail at the back.
    snake: VecDeque<Point>,
    direction: Direction,
    /// Buffered turns, so two quick key presses within one tick
    /// (e.g. Up then Left while moving Right) both take effect
    /// instead of the second one looking like a reversal.
    pending: VecDeque<Direction>,
    food: Point,
    score: u32,
    status: Status,
    rng: SimpleRng,
    last_cardinal: Option<Direction>,
}

impl Game {
    /// Start a game on a `width` x `height` board, seeded from the clock.
    pub fn new(width: i32, height: i32) -> Self {
        Self::with_rng(width, height, SimpleRng::from_entropy())
    }

    /// Start a game with a fixed seed, for deterministic tests.
    #[cfg(test)]
    pub fn with_seed(width: i32, height: i32, seed: u64) -> Self {
        Self::with_rng(width, height, SimpleRng::from_seed(seed))
    }

    fn with_rng(width: i32, height: i32, rng: SimpleRng) -> Self {
        assert!(width >= 5 && height >= 5, "board is too small");
        let cy = height / 2;
        let cx = width / 2;
        let snake: VecDeque<Point> = (0..3).map(|i| Point::new(cx - i, cy)).collect();
        let mut game = Self {
            width,
            height,
            snake,
            direction: Direction::Right,
            pending: VecDeque::new(),
            food: Point::new(0, 0),
            score: 0,
            status: Status::Running,
            rng,
            last_cardinal: None,
        };
        game.spawn_food();
        game
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn snake(&self) -> &VecDeque<Point> {
        &self.snake
    }

    pub fn food(&self) -> Point {
        self.food
    }

    pub fn score(&self) -> u32 {
        self.score
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// How long to wait between moves. The snake speeds up a little
    /// with every food eaten, down to a floor so it stays playable.
    pub fn tick_interval(&self) -> Duration {
        let eaten = (self.score / 10) as u64;
        let millis = 180u64.saturating_sub(eaten * 4).max(60);
        Duration::from_millis(millis)
    }

    /// Queue a turn. Reversals (and repeats of the current heading)
    /// are ignored, judged against the last queued turn so that
    /// fast double-turns still work.
    pub fn queue_direction(&mut self, dir: Direction) {
        if dir.is_cardinal() {
            if let Some(prev) = self.last_cardinal {
                if let Some(combined) = Direction::combine(prev, dir) {
                    self.last_cardinal = None;
                    if let Some(back) = self.pending.back_mut() {
                        if *back == prev {
                            *back = combined;
                            return;
                        }
                    }
                    self.queue_direction(combined);
                    return;
                }
            }
            self.last_cardinal = Some(dir);

            let reference = self.pending.back().copied().unwrap_or(self.direction);
            if dir == reference || dir == reference.opposite() {
                return;
            }
            if self.pending.len() < 3 {
                self.pending.push_back(dir);
            }
        } else {
            self.last_cardinal = None;
            let reference = self.pending.back().copied().unwrap_or(self.direction);
            if dir == reference || dir == reference.opposite() {
                return;
            }
            if self.pending.len() < 3 {
                self.pending.push_back(dir);
            }
        }
    }

    pub fn toggle_pause(&mut self) {
        self.status = match self.status {
            Status::Running => Status::Paused,
            Status::Paused => Status::Running,
            other => other,
        };
    }

    /// Advance the game by one step.
    pub fn tick(&mut self) {
        if self.status != Status::Running {
            return;
        }
        self.last_cardinal = None;
        if let Some(dir) = self.pending.pop_front() {
            self.direction = dir;
        }

        let head = *self.snake.front().expect("snake is never empty");
        let (dx, dy) = self.direction.delta();
        let new_head = Point::new(head.x + dx, head.y + dy);

        // Wall collision.
        if new_head.x < 0 || new_head.y < 0 || new_head.x >= self.width || new_head.y >= self.height
        {
            self.status = Status::GameOver;
            return;
        }

        let eating = new_head == self.food;

        // Self collision. When not eating, the tail cell is about to
        // be vacated, so moving into it is legal ("chasing the tail").
        let body_to_check = if eating {
            self.snake.len()
        } else {
            self.snake.len() - 1
        };
        if self.snake.iter().take(body_to_check).any(|&p| p == new_head) {
            self.status = Status::GameOver;
            return;
        }

        self.snake.push_front(new_head);
        if eating {
            self.score += 10;
            if self.snake.len() as i32 >= self.width * self.height {
                self.status = Status::Won;
            } else {
                self.spawn_food();
            }
        } else {
            self.snake.pop_back();
        }
    }

    /// Place food on a random free cell, never on the snake.
    fn spawn_food(&mut self) {
        let free: Vec<Point> = (0..self.height)
            .flat_map(|y| (0..self.width).map(move |x| Point::new(x, y)))
            .filter(|p| !self.snake.contains(p))
            .collect();
        if free.is_empty() {
            self.status = Status::Won;
            return;
        }
        self.food = free[self.rng.below(free.len())];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(game: &Game) -> Point {
        *game.snake().front().unwrap()
    }

    #[test]
    fn starts_running_with_length_three() {
        let game = Game::with_seed(20, 15, 42);
        assert_eq!(game.status(), Status::Running);
        assert_eq!(game.snake().len(), 3);
        assert_eq!(game.score(), 0);
    }

    #[test]
    fn moves_forward_each_tick() {
        let mut game = Game::with_seed(20, 15, 42);
        let before = head(&game);
        game.tick();
        assert_eq!(head(&game), Point::new(before.x + 1, before.y));
        assert_eq!(game.snake().len(), 3);
    }

    #[test]
    fn reversing_direction_is_ignored() {
        let mut game = Game::with_seed(20, 15, 42);
        let before = head(&game);
        game.queue_direction(Direction::Left); // currently moving Right
        game.tick();
        assert_eq!(head(&game), Point::new(before.x + 1, before.y));
    }

    #[test]
    fn quick_double_turn_is_buffered() {
        let mut game = Game::with_seed(20, 15, 42);
        let before = head(&game);
        // Queue DownRight (diagonal) then Up within one tick:
        // both turns should buffer and apply sequentially across ticks.
        game.queue_direction(Direction::DownRight);
        game.queue_direction(Direction::Up);
        game.tick();
        assert_eq!(head(&game), Point::new(before.x + 1, before.y + 1));
        game.tick();
        assert_eq!(head(&game), Point::new(before.x + 1, before.y));
        assert_eq!(game.status(), Status::Running);
    }

    #[test]
    fn eating_food_grows_snake_and_scores() {
        let mut game = Game::with_seed(20, 15, 42);
        let h = head(&game);
        game.food = Point::new(h.x + 1, h.y); // directly ahead
        game.tick();
        assert_eq!(game.snake().len(), 4);
        assert_eq!(game.score(), 10);
        assert!(!game.snake().contains(&game.food()));
    }

    #[test]
    fn hitting_a_wall_ends_the_game() {
        let mut game = Game::with_seed(10, 10, 7);
        for _ in 0..20 {
            game.tick();
            if game.status() == Status::GameOver {
                break;
            }
        }
        assert_eq!(game.status(), Status::GameOver);
    }

    #[test]
    fn biting_itself_ends_the_game() {
        let mut game = Game::with_seed(20, 15, 42);
        // Hand-build a coil: head at (5,5) moving Right, body wraps
        // around so the cell ahead, (6,5), is part of the body.
        game.snake = VecDeque::from([
            Point::new(5, 5),
            Point::new(5, 6),
            Point::new(6, 6),
            Point::new(6, 5),
            Point::new(7, 5),
        ]);
        game.direction = Direction::Right;
        game.food = Point::new(0, 0);
        game.tick();
        assert_eq!(game.status(), Status::GameOver);
    }

    #[test]
    fn chasing_the_tail_is_allowed() {
        let mut game = Game::with_seed(20, 15, 42);
        // Same coil, but (6,5) is now the tail, which vacates this tick.
        game.snake = VecDeque::from([
            Point::new(5, 5),
            Point::new(5, 6),
            Point::new(6, 6),
            Point::new(6, 5),
        ]);
        game.direction = Direction::Right;
        game.food = Point::new(0, 0);
        game.tick();
        assert_eq!(game.status(), Status::Running);
        assert_eq!(head(&game), Point::new(6, 5));
    }

    #[test]
    fn food_never_spawns_on_the_snake() {
        for seed in 0..200 {
            let game = Game::with_seed(8, 8, seed);
            assert!(!game.snake().contains(&game.food()), "seed {seed}");
        }
    }

    #[test]
    fn pause_stops_movement() {
        let mut game = Game::with_seed(20, 15, 42);
        game.toggle_pause();
        let before = head(&game);
        game.tick();
        assert_eq!(head(&game), before);
        game.toggle_pause();
        game.tick();
        assert_ne!(head(&game), before);
    }

    #[test]
    fn speed_increases_with_score_but_has_a_floor() {
        let mut game = Game::with_seed(20, 15, 42);
        let start = game.tick_interval();
        game.score = 100;
        assert!(game.tick_interval() < start);
        game.score = 100_000;
        assert_eq!(game.tick_interval(), Duration::from_millis(60));
    }

    #[test]
    fn diagonal_movement() {
        let mut game = Game::with_seed(20, 15, 42);
        let before = head(&game);
        game.queue_direction(Direction::DownRight);
        game.tick();
        assert_eq!(head(&game), Point::new(before.x + 1, before.y + 1));
        assert_eq!(game.status(), Status::Running);
    }

    #[test]
    fn diagonal_reversing_is_rejected() {
        let mut game = Game::with_seed(20, 15, 42);
        let before = head(&game);
        game.direction = Direction::DownRight;
        game.queue_direction(Direction::UpLeft); // opposite of DownRight
        game.tick();
        assert_eq!(head(&game), Point::new(before.x + 1, before.y + 1)); // continued DownRight
    }

    #[test]
    fn diagonal_eating_food() {
        let mut game = Game::with_seed(20, 15, 42);
        let h = head(&game);
        game.food = Point::new(h.x + 1, h.y + 1); // DownRight diagonally ahead
        game.queue_direction(Direction::DownRight);
        game.tick();
        assert_eq!(game.snake().len(), 4);
        assert_eq!(game.score(), 10);
        assert_eq!(head(&game), Point::new(h.x + 1, h.y + 1));
    }

    #[test]
    fn combination_order_both_ways() {
        let mut game1 = Game::with_seed(20, 15, 42);
        let before = head(&game1);
        game1.queue_direction(Direction::Up);
        game1.queue_direction(Direction::Left);
        game1.tick();
        assert_eq!(head(&game1), Point::new(before.x - 1, before.y - 1));

        let mut game2 = Game::with_seed(20, 15, 42);
        let before2 = head(&game2);
        game2.queue_direction(Direction::Left);
        game2.queue_direction(Direction::Up);
        game2.tick();
        assert_eq!(head(&game2), Point::new(before2.x - 1, before2.y - 1));
    }

    #[test]
    fn combination_still_works_when_first_key_is_reversal() {
        let mut game = Game::with_seed(20, 15, 42);
        let before = head(&game);
        game.direction = Direction::Right;
        game.queue_direction(Direction::Left); // normally rejected as reversal
        game.queue_direction(Direction::Up);   // combines with Left to make UpLeft
        game.tick();
        assert_eq!(head(&game), Point::new(before.x - 1, before.y - 1));
    }

    #[test]
    fn tick_separates_keys_no_combination() {
        let mut game = Game::with_seed(20, 15, 42);
        let before = head(&game);
        game.queue_direction(Direction::Up);
        game.tick(); // moves Up
        assert_eq!(head(&game), Point::new(before.x, before.y - 1));
        game.queue_direction(Direction::Left);
        game.tick(); // moves Left
        assert_eq!(head(&game), Point::new(before.x - 1, before.y - 1));
    }

    #[test]
    fn opposite_keys_do_not_combine() {
        let mut game = Game::with_seed(20, 15, 42);
        let before = head(&game);
        game.queue_direction(Direction::Up);
        game.queue_direction(Direction::Down); // opposite, should not combine into diagonal
        game.tick();
        assert_eq!(head(&game), Point::new(before.x, before.y - 1)); // only Up took effect
    }
}
