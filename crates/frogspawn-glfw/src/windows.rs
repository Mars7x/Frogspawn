//! What each window is told: a mod may open one of its own.

use libc::{c_int, c_uint, c_void};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub type Size = unsafe extern "C" fn(*mut c_void, c_int, c_int);
pub type Letter = unsafe extern "C" fn(*mut c_void, c_uint, c_int);

/// Far more than any game opens at once.
const MOST: usize = 16;

pub static WINDOWS: Kept = Kept(Mutex::new(Windows(Vec::new())));

pub struct Kept(Mutex<Windows>);

impl Kept {
    pub fn lock(&self) -> MutexGuard<'_, Windows> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Windows(Vec<Window>);

struct Window {
    /// Where GLFW has it: only ever compared.
    at: usize,
    told: Option<Size>,
    typed: Option<Letter>,
    /// Whether it's to be told its size, and has been in this round.
    tell: bool,
    done: bool,
}

impl Windows {
    fn get(&mut self, window: *mut c_void) -> Option<&mut Window> {
        self.0.iter_mut().find(|one| one.at == window as usize)
    }

    /// What's kept for a window, which may be new.
    fn kept(&mut self, window: *mut c_void) -> Option<&mut Window> {
        if window.is_null() {
            return None;
        }
        if self.get(window).is_none() && self.0.len() < MOST {
            self.0.push(Window {
                at: window as usize,
                told: None,
                typed: None,
                tell: false,
                done: false,
            });
        }
        self.get(window)
    }

    pub fn hears_size(&mut self, window: *mut c_void, told: Option<Size>) {
        if let Some(one) = self.kept(window) {
            one.told = told;
            one.tell = told.is_some();
        }
    }

    pub fn tell_size(&mut self, window: *mut c_void) {
        if let Some(one) = self.kept(window) {
            one.tell = true;
        }
    }

    /// A window that's still to be told its size, and how. Each comes once in a
    /// round: one that asks for a size whenever it's told waits for the next.
    pub fn next_to_tell(&mut self) -> Option<(*mut c_void, Size)> {
        let next = self
            .0
            .iter_mut()
            .find(|one| one.tell && !one.done && one.told.is_some())?;
        (next.tell, next.done) = (false, true);
        Some((next.at as *mut c_void, next.told?))
    }

    pub fn all_told(&mut self) {
        self.0.iter_mut().for_each(|one| one.done = false);
    }

    /// What the window heard letters with before. An error if it isn't kept.
    pub fn hears_letters(
        &mut self,
        window: *mut c_void,
        typed: Option<Letter>,
    ) -> Result<Option<Letter>, ()> {
        let one = self.kept(window).ok_or(())?;
        Ok(std::mem::replace(&mut one.typed, typed))
    }

    pub fn typed(&mut self, window: *mut c_void) -> Option<Letter> {
        self.get(window)?.typed
    }

    pub fn forget(&mut self, window: *mut c_void) {
        self.0.retain(|one| one.at != window as usize);
    }

    pub fn forget_all(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn told(_: *mut c_void, _: c_int, _: c_int) {}
    unsafe extern "C" fn typed(_: *mut c_void, _: c_uint, _: c_int) {}

    #[test]
    fn each_window_hears_its_own() {
        let (one, two) = (8 as *mut c_void, 16 as *mut c_void);
        let mut windows = Windows(Vec::new());
        windows.hears_size(one, Some(told));
        windows.hears_size(two, Some(told));
        let heard: Vec<_> = std::iter::from_fn(|| windows.next_to_tell()).collect();
        assert!(heard.iter().map(|(window, _)| *window).eq([one, two]));
        windows.all_told();
        assert!(windows.next_to_tell().is_none());
        // One that asks again as it's told isn't told for ever.
        windows.tell_size(two);
        let (window, _) = windows.next_to_tell().unwrap();
        assert_eq!(window, two);
        windows.tell_size(two);
        assert!(windows.next_to_tell().is_none());
        windows.all_told();
        assert!(windows.next_to_tell().is_some());
        windows.all_told();

        assert!(windows.hears_letters(one, Some(typed)).unwrap().is_none());
        assert!(windows.typed(one).is_some() && windows.typed(two).is_none());
        windows.forget(one);
        assert!(windows.typed(one).is_none());
        assert!(windows.hears_letters(std::ptr::null_mut(), None).is_err());
    }

    #[test]
    fn there_is_room_again_once_windows_close() {
        let mut windows = Windows(Vec::new());
        for at in 1..=100 {
            let window = (at * 8) as *mut c_void;
            windows.hears_size(window, Some(told));
            assert!(windows.next_to_tell().is_some());
            windows.forget(window);
        }
        for at in 1..=MOST + 1 {
            windows.tell_size((at * 8) as *mut c_void);
        }
        assert_eq!(windows.0.len(), MOST);
    }
}
