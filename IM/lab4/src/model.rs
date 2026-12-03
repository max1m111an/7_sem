use rand::{distributions::Open01, rngs::StdRng, Rng, SeedableRng};
use std::collections::VecDeque;

const MAX_ARRIVALS: usize = 100_000;
pub const MAX_CHANNELS: usize = 12;

macro_rules! choices {
    ($name:ident { $($variant:ident => $label:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => $label),+ }
            }
        }
    };
}

choices!(Flow {
    Regular => "Регулярный",
    Poisson => "Пуассоновский",
    Erlang => "Эрланга (k=2)",
});
choices!(Duration {
    Fixed => "Постоянная",
    Exponential => "Экспоненциальная",
    Uniform => "Равномерная",
});
choices!(Discipline {
    Fifo => "FIFO",
    Filo => "FILO",
});

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    pub multiplier: f64,
    pub mode: Option<Duration>,
}

impl Channel {
    pub const DEFAULT: Self = Self {
        multiplier: 1.0,
        mode: None,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub rate: f64,
    pub duration: Duration,
    pub mean: f64,
    pub flow: Flow,
    pub capacity: usize,
    pub shift: f64,
    pub seed: u64,
    pub discipline: Discipline,
    pub channel_count: usize,
    pub channels: [Channel; MAX_CHANNELS],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            rate: 13.0,
            duration: Duration::Exponential,
            mean: 4.5,
            flow: Flow::Poisson,
            capacity: 6,
            shift: 480.0,
            seed: 42,
            discipline: Discipline::Fifo,
            channel_count: 1,
            channels: [Channel::DEFAULT; MAX_CHANNELS],
        }
    }
}

impl Settings {
    pub fn posts(&self) -> &[Channel] {
        &self.channels[..self.channel_count]
    }

    /// Средний множитель длительности обслуживания по постам.
    pub fn mean_multiplier(&self) -> f64 {
        self.posts().iter().map(|post| post.multiplier).sum::<f64>() / self.channel_count as f64
    }

    /// Средняя интенсивность обслуживания одного канала, деталей в час.
    pub fn service_rate(&self) -> f64 {
        60.0 / (self.mean * self.mean_multiplier())
    }

    /// Загрузка системы ρ = λ / (n · μ).
    pub fn load(&self) -> f64 {
        self.rate / (self.channel_count as f64 * self.service_rate())
    }

    pub fn validate(self) -> Result<(), String> {
        if !self.rate.is_finite() || self.rate < 0.0 {
            return Err("Интенсивность должна быть конечным числом от нуля.".into());
        }
        if !self.shift.is_finite() || self.shift <= 0.0 {
            return Err("Длительность смены должна быть положительной.".into());
        }
        if !self.mean.is_finite() || self.mean <= 0.0 {
            return Err("Среднее время проверки должно быть положительным.".into());
        }
        if !(self.mean * 40.0 + self.shift).is_finite() {
            return Err("Длительность смены или проверки слишком велика.".into());
        }
        if self.rate * (self.shift / 60.0) > MAX_ARRIVALS as f64 {
            return Err(
                "Уменьшите длительность смены или интенсивность. Ожидается свыше 100 000 деталей."
                    .into(),
            );
        }
        if !(1..=MAX_CHANNELS).contains(&self.channel_count) {
            return Err(format!("Число постов должно быть от 1 до {MAX_CHANNELS}."));
        }
        for (index, post) in self.posts().iter().enumerate() {
            let mean = self.mean * post.multiplier;
            if !(mean > 0.0 && (mean * 40.0 + self.shift).is_finite()) {
                return Err(format!(
                    "Пост №{}: проверьте множитель длительности.",
                    index + 1
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub id: usize,
    pub arrival: f64,
    pub duration: f64,
    pub service_seed: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub part: Part,
    pub start: Option<f64>,
    pub finish: Option<f64>,
    pub rejected: bool,
    pub channel: Option<usize>,
    pub service: Option<f64>,
}

impl Record {
    pub fn status(&self) -> &'static str {
        if self.rejected {
            "Отказ"
        } else if self.finish.is_some() {
            "Проверена"
        } else if self.start.is_some() {
            "На посту"
        } else {
            "В очереди"
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    pub arrived: usize,
    pub completed: usize,
    pub rejected: usize,
    pub remaining: usize,
    pub throughput: f64,
    pub refusal: Option<f64>,
    pub wait: Option<f64>,
    pub wait_p95: Option<f64>,
    pub mean_queue: f64,
    pub max_queue: usize,
    pub utilization: f64,
    pub input_rate: f64,
    pub input_stats: Sample,
    pub output_stats: Sample,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub metrics: Metrics,
    pub records: Vec<Record>,
    pub queue: Vec<(f64, f64)>,
    pub departures: Vec<f64>,
    pub channels: Vec<ChannelStats>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeriesPoint {
    pub x: f64,
    pub metrics: Metrics,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub by_rate: Vec<SeriesPoint>,
    pub by_service: Vec<SeriesPoint>,
    pub by_channels: Vec<SeriesPoint>,
    pub settings: Settings,
}

/// Линейный профиль интенсивности от начала к концу смены.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    pub start: f64,
    pub end: f64,
}

impl Ramp {
    pub fn at(self, time: f64, shift: f64) -> f64 {
        if !(shift > 0.0) {
            return self.start;
        }
        let progress = (time / shift).clamp(0.0, 1.0);
        self.start + (self.end - self.start) * progress
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dynamic {
    pub settings: Settings,
    pub rate: Ramp,
    pub service: Ramp,
    pub segments: usize,
}

impl Dynamic {
    pub fn validate(&self) -> Result<(), String> {
        self.settings.validate()?;
        if !(1..=240).contains(&self.segments) {
            return Err("Число шагов профиля должно быть от 1 до 240.".into());
        }
        if !(self.rate.start.is_finite()
            && self.rate.end.is_finite()
            && self.rate.start >= 0.0
            && self.rate.end >= 0.0)
        {
            return Err("Интенсивность входного потока должна быть неотрицательной.".into());
        }
        if !(self.service.start.is_finite()
            && self.service.end.is_finite()
            && self.service.start > 0.0
            && self.service.end > 0.0)
        {
            return Err("Интенсивность обслуживания должна быть положительной.".into());
        }
        let peak = self.rate.start.max(self.rate.end);
        if peak * (self.settings.shift / 60.0) > MAX_ARRIVALS as f64 {
            return Err(
                "Пиковая интенсивность слишком велика для выбранной смены. Ожидается свыше 100 000 деталей."
                    .into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DynamicRun {
    pub run: Run,
    pub dynamic: Dynamic,
}

/// Прогоняет серию смен, меняя по одному параметру.
///
/// В первой серии меняется интенсивность входного потока λ, во второй —
/// интенсивность обслуживания μ, в третьей — число каналов n от 1 до 12.
/// Остальные параметры берутся из `settings`.
pub fn sweep(
    settings: Settings,
    rates: (f64, f64),
    services: (f64, f64),
    points: usize,
) -> Result<Series, String> {
    settings.validate()?;
    if points < 2 {
        return Err("Число точек на графике должно быть не меньше двух.".into());
    }
    if !(rates.0.is_finite() && rates.1.is_finite() && rates.0 >= 0.0 && rates.1 > rates.0) {
        return Err(
            "Проверьте диапазон интенсивности λ: минимум от нуля, максимум больше минимума.".into(),
        );
    }
    if !(services.0.is_finite()
        && services.1.is_finite()
        && services.0 > 0.0
        && services.1 > services.0)
    {
        return Err("Проверьте диапазон интенсивности μ: значения должны быть положительными, максимум больше минимума.".into());
    }
    let multiplier = settings.mean_multiplier();
    let step = |index: usize| index as f64 / (points - 1) as f64;
    let mut by_rate = Vec::with_capacity(points);
    for index in 0..points {
        let rate = rates.0 + (rates.1 - rates.0) * step(index);
        let point = Settings { rate, ..settings };
        let parts = generate(point).map_err(|error| format!("λ = {rate:.2} дет./ч: {error}"))?;
        let run = simulate(&parts, point, false);
        by_rate.push(SeriesPoint {
            x: rate,
            metrics: run.metrics,
        });
    }
    let mut by_service = Vec::with_capacity(points);
    for index in 0..points {
        let service = services.0 + (services.1 - services.0) * step(index);
        let mean = 60.0 / (service * multiplier);
        let point = Settings { mean, ..settings };
        let parts = generate(point).map_err(|error| format!("μ = {service:.2} дет./ч: {error}"))?;
        let run = simulate(&parts, point, false);
        by_service.push(SeriesPoint {
            x: point.service_rate(),
            metrics: run.metrics,
        });
    }
    let mut by_channels = Vec::with_capacity(MAX_CHANNELS);
    let base_mean = settings.mean * multiplier;
    for channel_count in 1..=MAX_CHANNELS {
        let mut point = Settings {
            channel_count,
            ..settings
        };
        // Средняя интенсивность обслуживания μ остаётся такой же, как в
        // настройках, даже если у постов разные множители длительности.
        point.mean = base_mean / point.mean_multiplier();
        let parts = generate(point).map_err(|error| format!("n = {channel_count}: {error}"))?;
        let run = simulate(&parts, point, false);
        by_channels.push(SeriesPoint {
            x: channel_count as f64,
            metrics: run.metrics,
        });
    }
    Ok(Series {
        by_rate,
        by_service,
        by_channels,
        settings,
    })
}

pub fn generate(settings: Settings) -> Result<Vec<Part>, String> {
    settings.validate()?;
    if settings.rate == 0.0 {
        return Ok(Vec::new());
    }
    let mut arrivals = StdRng::seed_from_u64(settings.seed);
    let mut durations = StdRng::seed_from_u64(settings.seed ^ 0xA94D_B621_8AF5_E083);
    let interval = 60.0 / settings.rate;
    let mut parts = Vec::new();
    let mut time = 0.0;
    for id in 1..=MAX_ARRIVALS + 1 {
        time = match settings.flow {
            Flow::Regular => id as f64 * interval,
            Flow::Poisson => time + exponential(&mut arrivals, interval),
            Flow::Erlang => {
                time + exponential(&mut arrivals, interval / 2.0)
                    + exponential(&mut arrivals, interval / 2.0)
            }
        };
        if time >= settings.shift {
            return Ok(parts);
        }
        if id > MAX_ARRIVALS {
            return Err("За смену поступило свыше 100 000 деталей. Уменьшите нагрузку.".into());
        }
        parts.push(Part {
            id,
            arrival: time,
            duration: settings.mean,
            service_seed: Some(durations.gen()),
        });
    }
    Ok(parts)
}

fn exponential(rng: &mut StdRng, mean: f64) -> f64 {
    let uniform: f64 = rng.sample(Open01);
    -uniform.ln() * mean
}

pub fn generate_dynamic(dynamic: &Dynamic) -> Result<Vec<Part>, String> {
    dynamic.validate()?;
    let settings = dynamic.settings;
    let shift = settings.shift;
    let mut arrivals = StdRng::seed_from_u64(settings.seed);
    let mut durations = StdRng::seed_from_u64(settings.seed ^ 0xA94D_B621_8AF5_E083);
    let mut parts = Vec::new();
    let mut id = 1;
    let mut push = |time: f64, parts: &mut Vec<Part>, id: &mut usize| -> Result<(), String> {
        if *id > MAX_ARRIVALS {
            return Err("За смену поступило свыше 100 000 деталей. Уменьшите нагрузку.".into());
        }
        parts.push(Part {
            id: *id,
            arrival: time,
            duration: settings.mean,
            service_seed: Some(durations.gen()),
        });
        *id += 1;
        Ok(())
    };
    for segment in 0..dynamic.segments {
        let start = shift * segment as f64 / dynamic.segments as f64;
        let end = shift * (segment + 1) as f64 / dynamic.segments as f64;
        let rate = dynamic.rate.at((start + end) / 2.0, shift);
        if rate <= 0.0 {
            continue;
        }
        let interval = 60.0 / rate;
        let mut time = start;
        match settings.flow {
            Flow::Regular => {
                while time < end {
                    push(time, &mut parts, &mut id)?;
                    time += interval;
                }
            }
            Flow::Poisson => loop {
                time += exponential(&mut arrivals, interval);
                if time >= end {
                    break;
                }
                push(time, &mut parts, &mut id)?;
            },
            Flow::Erlang => loop {
                time += exponential(&mut arrivals, interval / 2.0)
                    + exponential(&mut arrivals, interval / 2.0);
                if time >= end {
                    break;
                }
                push(time, &mut parts, &mut id)?;
            },
        }
    }
    Ok(parts)
}

pub fn run_dynamic(dynamic: Dynamic, keep_queue: bool) -> Result<DynamicRun, String> {
    let parts = generate_dynamic(&dynamic)?;
    let settings = dynamic.settings;
    let service = dynamic.service;
    let shift = settings.shift;
    let multiplier = settings.mean_multiplier();
    let run = simulate_with(&parts, settings, keep_queue, &|_part, time| {
        60.0 / (service.at(time, shift) * multiplier)
    });
    Ok(DynamicRun { run, dynamic })
}

pub fn simulate(parts: &[Part], settings: Settings, keep_queue: bool) -> Run {
    simulate_with(parts, settings, keep_queue, &|part, _| part.duration)
}

fn simulate_with(
    parts: &[Part],
    settings: Settings,
    keep_queue: bool,
    base_mean: &dyn Fn(&Part, f64) -> f64,
) -> Run {
    let shift = settings.shift;
    let mut records: Vec<_> = parts
        .iter()
        .filter(|part| part.arrival < shift)
        .map(|&part| Record {
            part,
            start: None,
            finish: None,
            rejected: false,
            channel: None,
            service: None,
        })
        .collect();
    if !records.is_sorted_by_key(|record| (record.part.arrival, record.part.id)) {
        records.sort_by(|left, right| {
            left.part
                .arrival
                .total_cmp(&right.part.arrival)
                .then_with(|| left.part.id.cmp(&right.part.id))
        });
    }
    let mut waiting: VecDeque<usize> = VecDeque::new();
    let mut queue = if keep_queue {
        vec![(0.0, 0.0)]
    } else {
        Vec::new()
    };
    let mut next = 0;
    let mut active = vec![None::<(usize, f64)>; settings.channel_count];
    let mut channel_services = vec![Vec::new(); settings.channel_count];
    let mut channel_departures = vec![Vec::new(); settings.channel_count];
    let mut busy = vec![0.0; settings.channel_count];
    let mut departures = Vec::new();
    let mut max_queue = 0;
    let mut queue_area = 0.0;
    let mut last_queue_time = 0.0;

    loop {
        let arrival = records
            .get(next)
            .map_or(f64::INFINITY, |record| record.part.arrival);
        let finish = active
            .iter()
            .flatten()
            .map(|&(_, time)| time)
            .fold(f64::INFINITY, f64::min);
        let time = arrival.min(finish);
        if time > shift {
            break;
        }
        let previous_length = waiting.len();
        queue_area += previous_length as f64 * (time - last_queue_time);
        last_queue_time = time;
        for (channel, slot) in active.iter_mut().enumerate() {
            if let Some((index, _)) = slot.filter(|&(_, finish)| finish == time) {
                records[index].finish = Some(time);
                channel_departures[channel].push(time);
                departures.push(time);
                *slot = None;
            }
        }
        if time < shift {
            for (channel, slot) in active
                .iter_mut()
                .enumerate()
                .filter(|(_, slot)| slot.is_none())
            {
                let selected = match settings.discipline {
                    Discipline::Fifo => waiting.pop_front(),
                    Discipline::Filo => waiting.pop_back(),
                };
                let Some(index) = selected else { break };
                let mean = base_mean(&records[index].part, time);
                *slot = Some(start_service(
                    &mut records,
                    index,
                    time,
                    channel,
                    settings,
                    mean,
                ));
                collect_service(
                    slot.unwrap().1,
                    time,
                    shift,
                    &records[index],
                    &mut channel_services[channel],
                    &mut busy[channel],
                );
            }
        }
        if time == arrival {
            if let Some(channel) = active.iter().position(Option::is_none) {
                let mean = base_mean(&records[next].part, time);
                let entry = start_service(&mut records, next, time, channel, settings, mean);
                collect_service(
                    entry.1,
                    time,
                    shift,
                    &records[next],
                    &mut channel_services[channel],
                    &mut busy[channel],
                );
                active[channel] = Some(entry);
            } else if waiting.len() < settings.capacity {
                waiting.push_back(next);
                max_queue = max_queue.max(waiting.len());
            } else {
                records[next].rejected = true;
            }
            next += 1;
        }
        if keep_queue && waiting.len() != previous_length {
            queue.push((time, waiting.len() as f64));
        }
    }
    if keep_queue {
        queue.push((shift, waiting.len() as f64));
    }
    queue_area += waiting.len() as f64 * (shift - last_queue_time);
    let channels: Vec<_> = channel_services
        .iter()
        .zip(&channel_departures)
        .zip(&busy)
        .map(|((services, times), busy)| ChannelStats {
            started: services.len(),
            completed: times.len(),
            throughput: times.len() as f64 * 60.0 / shift,
            utilization: busy / shift,
            service: describe(services.iter().copied()),
            output: gaps(times.iter().copied()),
        })
        .collect();
    let utilization = channels
        .iter()
        .map(|channel| channel.utilization)
        .sum::<f64>()
        / settings.channel_count as f64;
    let metrics = measure(
        &records,
        &departures,
        shift,
        max_queue,
        utilization,
        queue_area / shift,
    );
    Run {
        metrics,
        records,
        queue,
        departures,
        channels,
    }
}

fn start_service(
    records: &mut [Record],
    index: usize,
    time: f64,
    channel: usize,
    settings: Settings,
    base_mean: f64,
) -> (usize, f64) {
    let record = &mut records[index];
    let post = settings.channels[channel];
    let mean = base_mean * post.multiplier;
    let duration = match (
        record.part.service_seed,
        post.mode.unwrap_or(settings.duration),
    ) {
        (Some(seed), Duration::Exponential) => -draw(seed, channel).ln() * mean,
        (Some(seed), Duration::Uniform) => (0.5 + draw(seed, channel)) * mean,
        _ => mean,
    };
    record.start = Some(time);
    record.channel = Some(channel + 1);
    record.service = Some(duration);
    (index, time + duration)
}

fn draw(seed: u64, channel: usize) -> f64 {
    // Смешивание SplitMix64 привязывает случайное число к паре «деталь — пост».
    let value = seed.wrapping_add((channel as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    let value = value ^ (value >> 31);
    ((value >> 12) as f64 + 0.5) / (1_u64 << 52) as f64
}

fn collect_service(
    finish: f64,
    start: f64,
    shift: f64,
    record: &Record,
    services: &mut Vec<f64>,
    busy: &mut f64,
) {
    services.push(record.service.expect("started record has a duration"));
    *busy += finish.min(shift) - start;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub count: usize,
    pub mean: Option<f64>,
    pub sd: Option<f64>,
    pub cv: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChannelStats {
    pub started: usize,
    pub completed: usize,
    pub throughput: f64,
    pub utilization: f64,
    pub service: Sample,
    pub output: Sample,
}

fn describe(values: impl Iterator<Item = f64>) -> Sample {
    let mut count = 0;
    let mut mean = 0.0;
    let mut squares = 0.0;
    for value in values {
        count += 1;
        let delta = value - mean;
        mean += delta / count as f64;
        squares += delta * (value - mean);
    }
    let sd = (count > 1).then(|| (squares.max(0.0) / (count - 1) as f64).sqrt());
    Sample {
        count,
        mean: (count > 0).then_some(mean),
        sd,
        cv: sd.filter(|_| mean > 0.0).map(|value| value / mean),
    }
}

fn gaps(mut times: impl Iterator<Item = f64>) -> Sample {
    let mut last = times.next().unwrap_or_default();
    describe(times.map(move |time| {
        let interval = time - last;
        last = time;
        interval
    }))
}

fn measure(
    records: &[Record],
    departures: &[f64],
    shift: f64,
    max_queue: usize,
    utilization: f64,
    mean_queue: f64,
) -> Metrics {
    let mut completed = 0;
    let mut rejected = 0;
    let mut waits = Vec::new();
    for record in records {
        completed += usize::from(record.finish.is_some());
        rejected += usize::from(record.rejected);
        if let Some(start) = record.start {
            waits.push(start - record.part.arrival);
        }
    }
    let arrived = records.len();
    let (wait, wait_p95) = if waits.is_empty() {
        (None, None)
    } else {
        let wait = waits.iter().sum::<f64>() / waits.len() as f64;
        let rank = (waits.len() * 95).div_ceil(100);
        let (_, value, _) = waits.select_nth_unstable_by(rank - 1, f64::total_cmp);
        (Some(wait), Some(*value))
    };
    Metrics {
        arrived,
        completed,
        rejected,
        remaining: arrived - completed - rejected,
        throughput: 60.0 * completed as f64 / shift,
        refusal: (arrived != 0).then(|| rejected as f64 / arrived as f64),
        wait,
        wait_p95,
        mean_queue,
        max_queue,
        utilization,
        input_rate: 60.0 * arrived as f64 / shift,
        input_stats: gaps(records.iter().map(|record| record.part.arrival)),
        output_stats: gaps(departures.iter().copied()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: usize, arrival: f64, duration: f64) -> Part {
        Part {
            id,
            arrival,
            duration,
            service_seed: None,
        }
    }

    #[test]
    fn control_scenario() {
        let parts = [part(1, 0.0, 6.0), part(2, 1.0, 8.0), part(3, 2.0, 2.0)];
        let settings = Settings {
            shift: 10.0,
            capacity: 2,
            ..Settings::default()
        };
        let fifo = simulate(&parts, settings, true);
        assert_eq!(fifo.records[1].start, Some(6.0));
        assert_eq!(fifo.metrics.completed, 1);
        let filo = simulate(
            &parts,
            Settings {
                discipline: Discipline::Filo,
                ..settings
            },
            true,
        );
        assert_eq!(filo.records[2].start, Some(6.0));
        assert_eq!(filo.metrics.completed, 2);
    }

    #[test]
    fn mean_queue_is_time_average() {
        let parts = [part(1, 0.0, 6.0), part(2, 1.0, 1.0), part(3, 2.0, 1.0)];
        let run = simulate(
            &parts,
            Settings {
                shift: 10.0,
                capacity: 10,
                channel_count: 1,
                ..Settings::default()
            },
            false,
        );
        assert!((run.metrics.mean_queue - 1.0).abs() < 1e-9);
    }

    #[test]
    fn overflow_prior_completion_and_horizon() {
        let parts = [
            part(1, 0.0, 3.0),
            part(2, 1.0, 5.0),
            part(3, 2.0, 2.0),
            part(5, 3.0, 4.0),
            part(4, 3.0, 2.0),
            part(6, 8.0, 1.0),
        ];
        let run = simulate(
            &parts,
            Settings {
                shift: 8.0,
                capacity: 1,
                ..Settings::default()
            },
            true,
        );
        assert_eq!(run.records[1].start, Some(3.0));
        assert_eq!(run.records[1].finish, Some(8.0));
        assert!(run.records[2].rejected);
        assert_eq!(run.records[3].part.id, 4);
        assert_eq!(run.records[3].start, None);
        assert!(run.records[4].rejected);
        let m = run.metrics;
        assert_eq!(m.arrived, m.completed + m.remaining + m.rejected);
        assert_eq!(m.utilization, 1.0);
    }

    #[test]
    fn empty_flow_and_zero_capacity() {
        let settings = Settings {
            rate: 0.0,
            capacity: 0,
            shift: 10.0,
            ..Settings::default()
        };
        let empty = simulate(&generate(settings).unwrap(), settings, true);
        assert_eq!(empty.metrics.throughput, 0.0);
        assert_eq!(empty.metrics.refusal, None);
        assert_eq!(empty.metrics.wait_p95, None);
        let parts = [part(1, 1.0, 2.0), part(2, 2.0, 2.0), part(3, 3.0, 2.0)];
        let run = simulate(&parts, settings, false);
        assert_eq!((run.metrics.completed, run.metrics.rejected), (2, 1));
    }

    #[test]
    fn sweep_varies_one_parameter_per_series() {
        let settings = Settings {
            shift: 60.0,
            capacity: 10,
            ..Settings::default()
        };
        let series = sweep(settings, (0.0, 20.0), (5.0, 25.0), 5).unwrap();
        assert_eq!(series.by_rate.len(), 5);
        assert_eq!(series.by_service.len(), 5);
        assert_eq!(series.by_channels.len(), MAX_CHANNELS);
        assert_eq!(series.by_rate[0].x, 0.0);
        assert_eq!(series.by_rate[4].x, 20.0);
        assert!((series.by_service[0].x - 5.0).abs() < 1e-9);
        assert!((series.by_service[4].x - 25.0).abs() < 1e-9);
        assert_eq!(series.by_channels[0].x, 1.0);
        assert_eq!(series.by_channels[11].x, MAX_CHANNELS as f64);
    }

    #[test]
    fn sweep_channels_changes_throughput() {
        let settings = Settings {
            rate: 30.0,
            shift: 60.0,
            capacity: 0,
            flow: Flow::Regular,
            duration: Duration::Fixed,
            mean: 4.0,
            seed: 1,
            ..Settings::default()
        };
        let series = sweep(settings, (10.0, 20.0), (5.0, 25.0), 3).unwrap();
        let single = series.by_channels[0].metrics.completed;
        let parallel = series.by_channels[MAX_CHANNELS - 1].metrics.completed;
        assert!(parallel > single);
    }

    #[test]
    fn sweep_rejects_bad_ranges() {
        let settings = Settings::default();
        assert!(sweep(settings, (10.0, 5.0), (5.0, 25.0), 5).is_err());
        assert!(sweep(settings, (0.0, 20.0), (0.0, 25.0), 5).is_err());
        assert!(sweep(settings, (0.0, 20.0), (5.0, 25.0), 1).is_err());
    }

    #[test]
    fn ramp_interpolates_between_ends() {
        let ramp = Ramp {
            start: 10.0,
            end: 20.0,
        };
        assert_eq!(ramp.at(0.0, 100.0), 10.0);
        assert_eq!(ramp.at(50.0, 100.0), 15.0);
        assert_eq!(ramp.at(100.0, 100.0), 20.0);
        assert_eq!(ramp.at(-10.0, 100.0), 10.0);
        assert_eq!(ramp.at(200.0, 100.0), 20.0);
    }

    #[test]
    fn dynamic_run_applies_service_profile() {
        let settings = Settings {
            shift: 60.0,
            capacity: 50,
            channel_count: 1,
            flow: Flow::Regular,
            duration: Duration::Fixed,
            seed: 1,
            ..Settings::default()
        };
        let dynamic = Dynamic {
            settings,
            rate: Ramp {
                start: 30.0,
                end: 30.0,
            },
            service: Ramp {
                start: 12.0,
                end: 24.0,
            },
            segments: 6,
        };
        let result = run_dynamic(dynamic, true).unwrap();
        assert!(result.run.metrics.arrived >= 20);
        let durations: Vec<_> = result
            .run
            .records
            .iter()
            .filter_map(|record| record.service)
            .collect();
        assert!(!durations.is_empty());
        let shortest = durations.iter().copied().fold(f64::INFINITY, f64::min);
        let longest = durations.iter().copied().fold(0.0, f64::max);
        assert!(shortest < 3.0);
        assert!(longest > 4.0);
    }

    #[test]
    fn dynamic_run_changes_arrival_rate() {
        let settings = Settings {
            shift: 120.0,
            capacity: 50,
            channel_count: 2,
            flow: Flow::Regular,
            duration: Duration::Fixed,
            seed: 1,
            ..Settings::default()
        };
        let dynamic = Dynamic {
            settings,
            rate: Ramp {
                start: 0.0,
                end: 60.0,
            },
            service: Ramp {
                start: 20.0,
                end: 20.0,
            },
            segments: 12,
        };
        let first_half = Dynamic {
            rate: Ramp {
                start: 0.0,
                end: 30.0,
            },
            ..dynamic
        };
        let second_half = Dynamic {
            rate: Ramp {
                start: 30.0,
                end: 60.0,
            },
            ..dynamic
        };
        let all = run_dynamic(dynamic, false).unwrap().run.metrics.arrived;
        let first = run_dynamic(first_half, false).unwrap().run.metrics.arrived;
        let second = run_dynamic(second_half, false).unwrap().run.metrics.arrived;
        assert!(first < all);
        assert!(second > first);
    }

    #[test]
    fn generator_reproduces_requests() {
        let settings = Settings::default();
        assert_eq!(generate(settings).unwrap(), generate(settings).unwrap());
        assert_ne!(
            generate(settings).unwrap(),
            generate(Settings {
                seed: 43,
                ..settings
            })
            .unwrap()
        );
    }

    #[test]
    fn parallel_departures_and_queue_before_arrivals() {
        let mut settings = Settings {
            shift: 8.0,
            channel_count: 2,
            capacity: 1,
            ..Settings::default()
        };
        settings.channels[1].multiplier = 2.0;
        let parts = [
            part(1, 0.0, 4.0),
            part(2, 0.0, 2.0),
            part(3, 1.0, 2.0),
            part(4, 4.0, 2.0),
            part(5, 4.0, 1.0),
            part(6, 4.0, 1.0),
        ];
        let run = simulate(&parts, settings, true);
        assert!(run.records[5].rejected);
        assert_eq!(run.departures, vec![4.0, 4.0, 6.0, 7.0, 8.0]);
        assert_eq!(run.channels[0].completed, 3);
        assert_eq!(run.channels[1].completed, 2);
        assert_eq!(
            run.channels.iter().map(|post| post.throughput).sum::<f64>(),
            run.metrics.throughput
        );
    }

    #[test]
    fn queue_discipline_changes_the_output_with_two_channels() {
        let settings = Settings {
            shift: 9.0,
            channel_count: 2,
            ..Settings::default()
        };
        let parts = [
            part(1, 0.0, 6.0),
            part(2, 0.0, 10.0),
            part(3, 1.0, 8.0),
            part(4, 2.0, 2.0),
        ];
        let fifo = simulate(&parts, settings, true);
        let filo = simulate(
            &parts,
            Settings {
                discipline: Discipline::Filo,
                ..settings
            },
            true,
        );
        assert_eq!(fifo.departures, vec![6.0]);
        assert_eq!(filo.departures, vec![6.0, 8.0]);
    }
}
