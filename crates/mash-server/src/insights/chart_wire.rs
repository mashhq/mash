//! Old runtime chart defaults differ from the canonical hint's omission rules.
use mash_protocol::insights::{Chart, ChartOrientation};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error, ser::SerializeMap};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, fmt};

struct Fields<'a>(BTreeMap<String, &'a RawValue>);

impl<'de> Deserialize<'de> for Fields<'de> {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct FieldsVisitor;
        impl<'de> serde::de::Visitor<'de> for FieldsVisitor {
            type Value = Fields<'de>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a chart hint with unique field names")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut fields = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, &RawValue>()? {
                    if fields.insert(key, value).is_some() {
                        return Err(A::Error::custom("duplicate chart field"));
                    }
                }
                Ok(Fields(fields))
            }
        }
        decoder.deserialize_map(FieldsVisitor)
    }
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(decoder: D) -> Result<Chart, D::Error> {
    let raw = <&RawValue>::deserialize(decoder)?;
    let Fields(mut fields) = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
    for (name, value) in [("orientation", r#""vertical""#), ("overflow", "false")] {
        if fields.get(name).is_some_and(|value| value.get() == "null") {
            return Err(D::Error::custom("chart option cannot be null"));
        }
        fields
            .entry(name.to_owned())
            .or_insert(serde_json::from_str::<&RawValue>(value).map_err(D::Error::custom)?);
    }
    let chart = Chart::deserialize(
        serde::de::value::MapDeserializer::<_, serde_json::Error>::new(fields.into_iter()),
    )
    .map_err(D::Error::custom)?;
    shape(&chart)
        .then_some(chart)
        .ok_or_else(|| D::Error::custom("chart fields exceed their limits"))
}

pub(super) fn optional<'de, D: Deserializer<'de>>(decoder: D) -> Result<Option<Chart>, D::Error> {
    let raw = Option::<&RawValue>::deserialize(decoder)?;
    raw.map(deserialize).transpose().map_err(D::Error::custom)
}

fn name(value: &str) -> bool {
    (1..=256).contains(&value.chars().count())
}

fn shape(chart: &Chart) -> bool {
    name(&chart.x)
        && [&chart.y, &chart.x_end, &chart.color, &chart.facet]
            .iter()
            .all(|field| field.as_ref().is_none_or(|value| name(value)))
        && chart
            .color_domain
            .as_ref()
            .is_none_or(|values| values.len() <= 100)
        && chart
            .title
            .as_ref()
            .is_none_or(|value| value.chars().count() <= 1000)
        && chart
            .tooltip
            .as_ref()
            .is_none_or(|values| values.len() <= 32)
        && chart.bins.as_ref().is_none_or(|values| {
            (2..=201).contains(&values.len()) && values.iter().all(|value| value.is_finite())
        })
        && [&chart.x_title, &chart.y_title].iter().all(|value| {
            value
                .as_ref()
                .is_none_or(|value| value.chars().count() <= 256)
        })
}

pub(super) struct Wire<'a>(pub &'a Chart);

impl Serialize for Wire<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let chart = self.0;
        let mut map = serializer.serialize_map(Some(16))?;
        map.serialize_entry("type", &chart.kind)?;
        map.serialize_entry("x", &chart.x)?;
        map.serialize_entry("y", &chart.y)?;
        map.serialize_entry("x_end", &chart.x_end)?;
        map.serialize_entry("color", &chart.color)?;
        map.serialize_entry("color_domain", &chart.color_domain)?;
        map.serialize_entry("title", &chart.title)?;
        map.serialize_entry("facet", &chart.facet)?;
        map.serialize_entry("layout", &chart.layout)?;
        map.serialize_entry(
            "orientation",
            &chart.orientation.unwrap_or(ChartOrientation::Vertical),
        )?;
        map.serialize_entry("tooltip", &chart.tooltip)?;
        map.serialize_entry("bins", &chart.bins)?;
        map.serialize_entry("overflow", &chart.overflow.unwrap_or(false))?;
        map.serialize_entry("normalize", &chart.normalize)?;
        map.serialize_entry("x_title", &chart.x_title)?;
        map.serialize_entry("y_title", &chart.y_title)?;
        map.end()
    }
}
