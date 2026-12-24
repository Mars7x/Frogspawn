//! The native half of LWJGL 2, the library Minecraft up to 1.12.2 draws,
//! listens and plays sound with. LWJGL's own needs X11, and there's none for
//! ARM. This one opens its window with GLFW, on Wayland.
//!
//! The Java half is LWJGL's own but for the classes in `native/lwjgl2`, which
//! call [`window`]. Every function here is called by Java, by its name: what
//! it's given is as Java's side of it says.

#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

mod graphics;
mod java;
mod sound;
mod window;
