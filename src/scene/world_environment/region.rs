//! Resolve ordinary open-world weather from the installed TerritoryType and WeatherRate sheets.
use crate::assets::AsyncResource;
use anyhow::{Context, Result, bail, ensure};
use icexiv_data::excel::{Exd, Exh, Value};

pub struct RegionWeather {
    pub lvb: String,
    pub weather_id: u32,
    pub eorzea_seconds: f32,
}

async fn sheet_page(source: &impl AsyncResource, sheet: &str, id: u32) -> Result<(Exh, Vec<u8>)> {
    let header = Exh::parse(&source.read(&format!("exd/{sheet}.exh")).await?)?;
    let page = header.page_for_row(id).context("unknown sheet row")?;
    let suffix = header.languages().first().map_or("", |l| l.suffix());
    let data = source
        .read(&format!("exd/{sheet}_{}{suffix}.exd", page.start_id))
        .await?;
    Ok((header, data))
}

impl RegionWeather {
    /// Select a forced event owner without changing the forecast or its ET clock.
    /// Passing None restores the scheduled owner.
    pub async fn environment(
        &self,
        source: &impl AsyncResource,
        event_owner: Option<u32>,
    ) -> Result<super::WorldEnvironment> {
        super::WorldEnvironment::from_lvb_async(
            source,
            &self.lvb,
            0,
            0,
            event_owner.unwrap_or(self.weather_id),
        )
        .await
    }

    pub async fn lookup(
        source: &impl AsyncResource,
        territory: u32,
        unix_seconds: u64,
    ) -> Result<Self> {
        let (header, bytes) = sheet_page(source, "territorytype", territory).await?;
        let rows = Exd::parse(&bytes, &header)?;
        let row = rows.row(territory)?.context("missing territory")?;
        ensure!(
            header
                .columns()
                .get(12)
                .is_some_and(|column| column.offset == 50),
            "unknown TerritoryType WeatherRate layout"
        );
        let (Value::String(bg), Value::UInt8(rate)) = (row.field(1)?, row.field(12)?) else {
            bail!("invalid TerritoryType BG or weather rate")
        };
        let bg = std::str::from_utf8(bg)?;
        crate::paths::validate_game_path(bg)?;
        let lvb = format!("bg/{bg}.lvb");
        let rate = u32::from(rate);
        let (header, bytes) = sheet_page(source, "weatherrate", rate).await?;
        let rows = Exd::parse(&bytes, &header)?;
        let row = rows.row(rate)?.context("missing WeatherRate")?;
        ensure!(header.columns().len() == 16, "unknown WeatherRate layout");
        // One ET day is 4200 real seconds, with three forecast windows.
        let within_day = (unix_seconds % 4200) as u32;
        let increment = (8 * (within_day / 1400 + 1)) % 24;
        let base = (unix_seconds / 4200) as u32;
        let base = base.wrapping_mul(100).wrapping_add(increment);
        let step = (base << 11) ^ base;
        let roll = ((step >> 8) ^ step) % 100;
        let mut cumulative = 0;
        for i in (0..16).step_by(2) {
            let (Value::Int32(id), Value::UInt8(weight)) = (row.field(i)?, row.field(i + 1)?)
            else {
                bail!("invalid WeatherRate entry")
            };
            cumulative += u32::from(weight);
            if roll < cumulative {
                return Ok(Self {
                    lvb,
                    weather_id: id.try_into()?,
                    eorzea_seconds: within_day as f32 * (86400. / 4200.),
                });
            }
        }
        bail!("WeatherRate {rate} does not cover roll {roll}")
    }
}
