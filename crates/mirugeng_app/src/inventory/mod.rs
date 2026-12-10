//! Yaratıcı Envanter (`E`), 9-Slotlu Hotbar (`1..9` / Fare Tekerleği) ve Atomik Yerleştirilebilir Nesneler.
//!
//! Her yerleştirilen blok, meşale, fener veya ışık bloğu **tek bir atomik nesne** olarak tutulur:
//! - Tek sağ tıkla 1 m blok / meşale / fener / kamp ateşi koyulur (512 küçük vokselle parçalanmaz).
//! - Tek sol tıkla nesnenin tamamı (ve varsa dinamik nokta ışığı) anında kaldırılır.

mod hud;
mod icons;
mod items;
mod recipes;
mod state;
mod vitals;

#[cfg(test)]
mod tests;

pub use hud::{draw_hotbar_strip, draw_inventory_overlay, inventory_hit_test, InventoryHit};
pub use icons::draw_item_icon;
pub use items::{BuildAxisMode, ItemKind, ALL_ITEMS};
pub use state::{DragSource, InventoryState};
pub use vitals::SurvivalVitals;
