use rand::{distributions::Open01, rngs::StdRng, Rng, SeedableRng};
use std::collections::VecDeque;

const MAX_ARRIVALS: usize = 100_000;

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
});
choices!(Duration {
    Fixed => "Постоянная",
    Exponential => "Экспоненциальная",
});
choices!(Discipline {
    Fifo => "FIFO",
    Filo => "FILO",
});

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
        }
    }
}

impl Settings {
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
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub id: usize,
    pub arrival: f64,
    pub duration: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub part: Part,
    pub start: Option<f64>,
    pub finish: Option<f64>,
    pub rejected: bool,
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

pub const MEASURES: [&str; 10] = [
    "Выпуск, дет./ч",
    "Поступило",
    "Проверено",
    "Отказов",
    "Осталось",
    "Доля отказов, %",
    "Ожидание, мин",
    "P95 ожидания, мин",
    "Пик очереди",
    "Загрузка, %",
];
pub const MEASURE_COUNT: usize = MEASURES.len();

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
    pub max_queue: usize,
    pub utilization: f64,
}

impl Metrics {
    pub fn values(&self) -> [Option<f64>; MEASURE_COUNT] {
        [
            Some(self.throughput),
            Some(self.arrived as f64),
            Some(self.completed as f64),
            Some(self.rejected as f64),
            Some(self.remaining as f64),
            self.refusal.map(|v| v * 100.0),
            self.wait,
            self.wait_p95,
            Some(self.max_queue as f64),
            Some(self.utilization * 100.0),
        ]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub metrics: Metrics,
    pub records: Vec<Record>,
    pub queue: Vec<(f64, f64)>,
}

pub struct WarehouseState {
    pub active: Option<usize>,
    pub queue: Vec<usize>,
}

impl Run {
    pub fn at(&self, time: f64) -> WarehouseState {
        let mut state = WarehouseState {
            active: None,
            queue: Vec::new(),
        };
        for record in self
            .records
            .iter()
            .take_while(|record| record.part.arrival <= time)
        {
            if record.rejected || record.finish.is_some_and(|finish| finish <= time) {
                continue;
            }
            if record.start.is_some_and(|start| start <= time) {
                state.active = Some(record.part.id);
            } else {
                state.queue.push(record.part.id);
            }
        }
        state
    }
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
        };
        if time >= settings.shift {
            return Ok(parts);
        }
        if id > MAX_ARRIVALS {
            return Err("За смену поступило свыше 100 000 деталей. Уменьшите нагрузку.".into());
        }
        let duration = match settings.duration {
            Duration::Fixed => settings.mean,
            Duration::Exponential => exponential(&mut durations, settings.mean),
        };
        parts.push(Part {
            id,
            arrival: time,
            duration,
        });
    }
    Ok(parts)
}

fn exponential(rng: &mut StdRng, mean: f64) -> f64 {
    let uniform: f64 = rng.sample(Open01);
    -uniform.ln() * mean
}

pub fn simulate(parts: &[Part], settings: Settings, keep_queue: bool) -> Run {
    let shift = settings.shift;
    let mut records: Vec<_> = parts
        .iter()
        .filter(|part| part.arrival < shift)
        .map(|&part| Record {
            part,
            start: None,
            finish: None,
            rejected: false,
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
    let mut active: Option<(usize, f64)> = None;
    let mut max_queue = 0;

    while next < records.len() || active.is_some_and(|(_, finish)| finish <= shift) {
        let arrival = records
            .get(next)
            .map_or(f64::INFINITY, |record| record.part.arrival);
        let previous_length = waiting.len();
        let time;
        if let Some((index, finish)) =
            active.filter(|&(_, finish)| finish <= shift && finish <= arrival)
        {
            time = finish;
            records[index].finish = Some(time);
            active = None;
            if time < shift {
                let selected = match settings.discipline {
                    Discipline::Fifo => waiting.pop_front(),
                    Discipline::Filo => waiting.pop_back(),
                };
                if let Some(index) = selected {
                    active = Some(start_service(&mut records, index, time));
                }
            }
        } else {
            time = arrival;
            if active.is_none() {
                active = Some(start_service(&mut records, next, time));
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
    let metrics = measure(&records, shift, max_queue);
    Run {
        metrics,
        records,
        queue,
    }
}

fn start_service(records: &mut [Record], index: usize, time: f64) -> (usize, f64) {
    let record = &mut records[index];
    record.start = Some(time);
    (index, time + record.part.duration)
}

fn measure(records: &[Record], shift: f64, max_queue: usize) -> Metrics {
    let mut completed = 0;
    let mut rejected = 0;
    let mut busy = 0.0;
    let mut waits = Vec::new();
    for record in records {
        completed += usize::from(record.finish.is_some());
        rejected += usize::from(record.rejected);
        if let Some(start) = record.start {
            busy += record.finish.unwrap_or(shift) - start;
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
        max_queue,
        utilization: busy / shift,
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
        assert_eq!(filo.at(2.0).queue, vec![2, 3]);
        assert_eq!(filo.at(6.0).active, Some(3));
        assert_eq!(filo.at(8.0).active, Some(2));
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
        assert_eq!(run.at(8.0).queue, vec![4]);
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
}
