//! How a foe's place goes over the network: in steps too small to see, at half the size.

/// A position within 65 m of the middle, to the nearest 2 mm.
pub mod position {
    use bevy::prelude::*;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    const STEPS: f32 = 500.0;

    pub fn serialize<S: Serializer>(at: &Vec3, to: S) -> Result<S::Ok, S::Error> {
        // As bytes, since numbers this large take a third one.
        at.to_array()
            .map(|part| ((part * STEPS).round() as i16).to_le_bytes())
            .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec3, D::Error> {
        let parts = <[[u8; 2]; 3]>::deserialize(from)?;
        Ok(Vec3::from_array(
            parts.map(|part| f32::from(i16::from_le_bytes(part)) / STEPS),
        ))
    }
}

/// An angle within `(-π, π]`, to the nearest ten-thousandth of a radian.
pub mod angle {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    const STEPS: f32 = 10_000.0;

    pub fn serialize<S: Serializer>(angle: &f32, to: S) -> Result<S::Ok, S::Error> {
        ((angle * STEPS).round() as i16).to_le_bytes().serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<f32, D::Error> {
        let part = <[u8; 2]>::deserialize(from)?;
        Ok(f32::from(i16::from_le_bytes(part)) / STEPS)
    }
}
