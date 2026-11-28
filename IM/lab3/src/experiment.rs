use crate::model::{
    generate, simulate, Discipline, Duration, Flow, Settings, MEASURES, MEASURE_COUNT,
};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
};

pub struct Experiment {
    pub settings: Settings,
    pub rates: Vec<f64>,
    pub repeats: usize,
    pub flows: Vec<Flow>,
    pub durations: Vec<Duration>,
}

impl Experiment {
    pub fn validate(&self) -> Result<(), String> {
        if self.rates.is_empty() || self.flows.is_empty() || self.durations.is_empty() {
            return Err(
                "Укажите интенсивности и выберите хотя бы один поток и режим длительности.".into(),
            );
        }
        if !(1..=500).contains(&self.repeats) {
            return Err("Число повторов должно быть от 1 до 500.".into());
        }
        for &rate in &self.rates {
            Settings {
                rate,
                ..self.settings
            }
            .validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub settings: Settings,
    pub repeats: usize,
    pub averages: [Option<f64>; MEASURE_COUNT],
    pub throughput_sd: Option<f64>,
}

#[derive(Clone, Copy, Default)]
struct Samples {
    count: usize,
    average: f64,
    squared_differences: f64,
}

impl Samples {
    fn add(&mut self, sample: f64) {
        self.count += 1;
        let difference = sample - self.average;
        self.average += difference / self.count as f64;
        self.squared_differences += difference * (sample - self.average);
    }

    fn average(self) -> Option<f64> {
        (self.count > 0).then_some(self.average)
    }

    fn deviation(self) -> Option<f64> {
        (self.count > 1)
            .then(|| (self.squared_differences.max(0.0) / (self.count - 1) as f64).sqrt())
    }
}

pub fn run_series(
    experiment: Experiment,
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<Summary>, String> {
    experiment.validate()?;
    let total = experiment.rates.len()
        * experiment.flows.len()
        * experiment.durations.len()
        * experiment.repeats;
    let mut done = 0;
    let mut rows = Vec::new();
    for flow in experiment.flows {
        for &duration in &experiment.durations {
            for &rate in &experiment.rates {
                let base = Settings {
                    flow,
                    duration,
                    rate,
                    ..experiment.settings
                };
                let mut measures = [[Samples::default(); MEASURE_COUNT]; 2];
                for repeat in 0..experiment.repeats {
                    let seed = base.seed.wrapping_add(repeat as u64);
                    let parts = generate(Settings { seed, ..base })?;
                    for (&discipline, samples) in Discipline::ALL.iter().zip(measures.iter_mut()) {
                        let run = simulate(&parts, Settings { discipline, ..base }, false);
                        for (aggregate, value) in samples.iter_mut().zip(run.metrics.values()) {
                            if let Some(value) = value {
                                aggregate.add(value);
                            }
                        }
                    }
                    done += 1;
                    if done == total || done % (total / 100).max(1) == 0 {
                        progress(done, total);
                    }
                }
                for (&discipline, samples) in Discipline::ALL.iter().zip(measures) {
                    rows.push(Summary {
                        settings: Settings { discipline, ..base },
                        repeats: experiment.repeats,
                        averages: samples.map(Samples::average),
                        throughput_sd: samples[0].deviation(),
                    });
                }
            }
        }
    }
    Ok(rows)
}

pub fn export_csv(path: &Path, rows: &[Summary]) -> io::Result<()> {
    let mut file = BufWriter::new(File::create(path)?);
    file.write_all(b"\xEF\xBB\xBF")?;
    write!(file, "Интенсивность, дет./ч;Поток;Длительность;Дисциплина;Повторы;Смена, мин;Мест в очереди;Время проверки, мин;Зерно")?;
    for heading in MEASURES {
        write!(file, ";{heading}")?;
    }
    file.write_all(";Стандартное отклонение выпуска, дет./ч\r\n".as_bytes())?;
    for row in rows {
        let settings = row.settings;
        write!(
            file,
            "{};{};{};{};{};{};{};{};{}",
            csv_number(settings.rate),
            settings.flow.label(),
            settings.duration.label(),
            settings.discipline.label(),
            row.repeats,
            csv_number(settings.shift),
            settings.capacity,
            csv_number(settings.mean),
            settings.seed,
        )?;
        for value in row.averages.into_iter().chain([row.throughput_sd]) {
            write!(file, ";{}", value.map(csv_number).unwrap_or_default())?;
        }
        file.write_all(b"\r\n")?;
    }
    file.flush()
}

fn csv_number(value: f64) -> String {
    value.to_string().replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_experiment_is_reproducible() {
        let experiment = || Experiment {
            settings: Settings::default(),
            rates: vec![0.0, 13.0],
            repeats: 4,
            flows: Flow::ALL.to_vec(),
            durations: Duration::ALL.to_vec(),
        };
        let rows = run_series(experiment(), |_, _| {}).unwrap();
        assert_eq!(rows, run_series(experiment(), |_, _| {}).unwrap());
        assert_eq!(rows.len(), 16);
        for pair in rows.chunks_exact(2) {
            assert_eq!(pair[0].averages[1], pair[1].averages[1]);
            assert_eq!(pair[0].settings.discipline, Discipline::Fifo);
            assert_eq!(pair[1].settings.discipline, Discipline::Filo);
        }
        assert_eq!(rows[0].averages[6], None);
        assert_eq!(rows[0].throughput_sd, Some(0.0));
    }
}
