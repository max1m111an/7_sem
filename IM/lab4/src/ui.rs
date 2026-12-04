use crate::{
    model::{
        generate, run_dynamic, simulate, sweep, Channel, Discipline, Duration, Dynamic, DynamicRun,
        Flow, Metrics, Ramp, Run, Series, Settings, MAX_CHANNELS,
    },
    visuals::{self, card, display, draw_chart, format_number, primary, Line, AMBER, MUTED},
};
use eframe::egui::{self, Color32, RichText, Ui};
use std::{
    ops::RangeInclusive,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

enum Message {
    Run(Run, Settings),
    Series(Series),
    Dynamic(DynamicRun),
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Single,
    Series,
    Dynamic,
}

impl Mode {
    const ALL: &'static [Self] = &[Self::Single, Self::Series, Self::Dynamic];

    fn label(self) -> &'static str {
        match self {
            Self::Single => "Один прогон",
            Self::Series => "Серия экспериментов",
            Self::Dynamic => "Динамические интенсивности",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Metric {
    Throughput,
    MeanQueue,
    MeanWait,
    Refusal,
    Utilization,
}

impl Metric {
    const ALL: &'static [Self] = &[
        Self::Throughput,
        Self::MeanQueue,
        Self::MeanWait,
        Self::Refusal,
        Self::Utilization,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Throughput => "Пропускная способность",
            Self::MeanQueue => "Средняя длина очереди",
            Self::MeanWait => "Среднее ожидание",
            Self::Refusal => "Доля отказов",
            Self::Utilization => "Загрузка постов",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Self::Throughput => "дет./ч",
            Self::MeanQueue => "деталей",
            Self::MeanWait => "мин",
            Self::Refusal | Self::Utilization => "%",
        }
    }

    fn value(self, metrics: &Metrics) -> Option<f64> {
        match self {
            Self::Throughput => Some(metrics.throughput),
            Self::MeanQueue => Some(metrics.mean_queue),
            Self::MeanWait => metrics.wait,
            Self::Refusal => metrics.refusal.map(|value| value * 100.0),
            Self::Utilization => Some(metrics.utilization * 100.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SeriesForm {
    lambda_min: f64,
    lambda_max: f64,
    service_min: f64,
    service_max: f64,
    points: usize,
}

impl Default for SeriesForm {
    fn default() -> Self {
        Self {
            lambda_min: 0.0,
            lambda_max: 60.0,
            service_min: 1.0,
            service_max: 60.0,
            points: 24,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DynamicForm {
    rate_start: f64,
    rate_end: f64,
    service_start: f64,
    service_end: f64,
    segments: usize,
}

impl Default for DynamicForm {
    fn default() -> Self {
        Self {
            rate_start: 4.0,
            rate_end: 20.0,
            service_start: 16.0,
            service_end: 8.0,
            segments: 12,
        }
    }
}

struct Form {
    rate: f64,
    shift: f64,
    capacity: usize,
    mean: f64,
    seed: u64,
    flow: Flow,
    duration: Duration,
    discipline: Discipline,
    posts: Vec<PostForm>,
}

struct PostForm {
    multiplier: f64,
    mode: Option<Duration>,
}

impl Form {
    fn settings(&self) -> Settings {
        let mut channels = [Channel::DEFAULT; MAX_CHANNELS];
        for (channel, post) in channels.iter_mut().zip(&self.posts) {
            *channel = Channel {
                multiplier: post.multiplier,
                mode: post.mode,
            };
        }
        Settings {
            rate: self.rate,
            shift: self.shift,
            capacity: self.capacity,
            mean: self.mean,
            seed: self.seed,
            flow: self.flow,
            duration: self.duration,
            discipline: self.discipline,
            channel_count: self.posts.len(),
            channels,
        }
    }
}

impl Default for Form {
    fn default() -> Self {
        let base = Settings::default();
        Self {
            rate: base.rate,
            shift: base.shift,
            capacity: base.capacity,
            mean: base.mean,
            seed: base.seed,
            flow: base.flow,
            duration: base.duration,
            discipline: base.discipline,
            posts: vec![
                PostForm {
                    multiplier: 1.0,
                    mode: None,
                },
                PostForm {
                    multiplier: 1.3,
                    mode: None,
                },
            ],
        }
    }
}

pub struct WarehouseApp {
    form: Form,
    mode: Mode,
    metric: Metric,
    series_form: SeriesForm,
    dynamic_form: DynamicForm,
    run: Option<(Run, Settings)>,
    series: Option<Series>,
    dynamic: Option<DynamicRun>,
    queue_plot: Vec<Line>,
    dynamic_queue_plot: Vec<Line>,
    receiver: Option<Receiver<Message>>,
    status: String,
    error: bool,
}

impl Default for WarehouseApp {
    fn default() -> Self {
        Self {
            form: Form::default(),
            mode: Mode::Single,
            metric: Metric::Throughput,
            series_form: SeriesForm::default(),
            dynamic_form: DynamicForm::default(),
            run: None,
            series: None,
            dynamic: None,
            queue_plot: Vec::new(),
            dynamic_queue_plot: Vec::new(),
            receiver: None,
            status: "Готово к запуску".into(),
            error: false,
        }
    }
}

impl WarehouseApp {
    pub fn new(context: &eframe::CreationContext<'_>) -> Self {
        visuals::theme(&context.egui_ctx);
        Self::default()
    }

    fn status(&mut self, text: impl Into<String>, error: bool) {
        self.status = text.into();
        self.error = error;
    }

    fn launch(
        &mut self,
        context: &egui::Context,
        name: &'static str,
        work: impl FnOnce() -> Message + Send + 'static,
    ) {
        let ctx = context.clone();
        let (sender, receiver) = mpsc::channel();
        let result = thread::Builder::new().name(name.into()).spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
        match result {
            Ok(_) => {
                self.receiver = Some(receiver);
                self.status("Выполняется расчёт…", false);
            }
            Err(error) => self.status(format!("Не удалось запустить расчёт. {error}"), true),
        }
    }

    fn start_run(&mut self, ctx: &egui::Context) {
        let settings = self.form.settings();
        if let Err(error) = settings.validate() {
            self.status(error, true);
            return;
        }
        self.launch(ctx, "one simulated shift", move || {
            match generate(settings) {
                Ok(parts) => Message::Run(simulate(&parts, settings, true), settings),
                Err(error) => Message::Error(error),
            }
        });
    }

    fn start_series(&mut self, ctx: &egui::Context) {
        let settings = self.form.settings();
        if let Err(error) = settings.validate() {
            self.status(error, true);
            return;
        }
        let series = self.series_form;
        self.launch(ctx, "parameter sweep", move || {
            match sweep(
                settings,
                (series.lambda_min, series.lambda_max),
                (series.service_min, series.service_max),
                series.points,
            ) {
                Ok(series) => Message::Series(series),
                Err(error) => Message::Error(error),
            }
        });
    }

    fn start_dynamic(&mut self, ctx: &egui::Context) {
        let settings = self.form.settings();
        if let Err(error) = settings.validate() {
            self.status(error, true);
            return;
        }
        let form = self.dynamic_form;
        self.launch(ctx, "dynamic intensity run", move || {
            let dynamic = Dynamic {
                settings,
                rate: Ramp {
                    start: form.rate_start,
                    end: form.rate_end,
                },
                service: Ramp {
                    start: form.service_start,
                    end: form.service_end,
                },
                segments: form.segments,
            };
            match run_dynamic(dynamic, true) {
                Ok(run) => Message::Dynamic(run),
                Err(error) => Message::Error(error),
            }
        });
    }

    fn poll(&mut self) {
        while let Some(receiver) = self.receiver.as_ref() {
            match receiver.try_recv() {
                Ok(Message::Run(mut run, settings)) => {
                    self.queue_plot = vec![Line {
                        label: String::new(),
                        values: std::mem::take(&mut run.queue),
                    }];
                    self.status(
                        format!(
                            "Смена рассчитана · поступило {} деталей",
                            run.metrics.arrived
                        ),
                        false,
                    );
                    self.run = Some((run, settings));
                    self.receiver = None;
                }
                Ok(Message::Series(series)) => {
                    self.status("Серия экспериментов рассчитана", false);
                    self.series = Some(series);
                    self.receiver = None;
                }
                Ok(Message::Dynamic(mut result)) => {
                    self.dynamic_queue_plot = vec![Line {
                        label: String::new(),
                        values: std::mem::take(&mut result.run.queue),
                    }];
                    self.status(
                        format!(
                            "Динамический прогон рассчитан · поступило {} деталей",
                            result.run.metrics.arrived
                        ),
                        false,
                    );
                    self.dynamic = Some(result);
                    self.receiver = None;
                }
                Ok(Message::Error(error)) => {
                    self.status(error, true);
                    self.receiver = None;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.status("Расчёт завершился с ошибкой.", true);
                    self.receiver = None;
                }
            }
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("settings")
            .resizable(false)
            .exact_width(298.0)
            .frame(
                egui::Frame::new()
                    .fill(visuals::PANEL)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Параметры системы");
                    ui.label(
                        RichText::new(
                            "Многоканальная СМО с очередью: до 12 постов и общая очередь.",
                        )
                        .small()
                        .color(MUTED),
                    );
                    ui.separator();
                    ui.add_enabled_ui(self.receiver.is_none(), |ui| {
                        ui.label(RichText::new("Условия эксперимента").strong());
                        slider_f64(
                            ui,
                            "Длительность смены",
                            &mut self.form.shift,
                            30.0..=1440.0,
                            " мин",
                            0,
                        );
                        slider_u64(ui, "Зерно генератора", &mut self.form.seed, 0..=9999);

                        ui.add_space(6.0);
                        ui.separator();
                        ui.label(RichText::new("Входной поток").strong());
                        if self.mode == Mode::Dynamic {
                            slider_f64(
                                ui,
                                "λ в начале смены",
                                &mut self.dynamic_form.rate_start,
                                0.0..=120.0,
                                " дет./ч",
                                1,
                            );
                            slider_f64(
                                ui,
                                "λ в конце смены",
                                &mut self.dynamic_form.rate_end,
                                0.0..=120.0,
                                " дет./ч",
                                1,
                            );
                        } else {
                            slider_f64(
                                ui,
                                "Интенсивность λ",
                                &mut self.form.rate,
                                0.0..=60.0,
                                " дет./ч",
                                1,
                            );
                        }
                        ui.label(RichText::new("Статистика входного потока").color(MUTED));
                        pick(ui, "flow", &mut self.form.flow, Flow::ALL, Flow::label);

                        ui.add_space(6.0);
                        ui.separator();
                        ui.label(RichText::new("Поток обслуживания").strong());
                        if self.mode == Mode::Dynamic {
                            slider_f64(
                                ui,
                                "μ в начале смены",
                                &mut self.dynamic_form.service_start,
                                0.5..=120.0,
                                " дет./ч",
                                1,
                            );
                            slider_f64(
                                ui,
                                "μ в конце смены",
                                &mut self.dynamic_form.service_end,
                                0.5..=120.0,
                                " дет./ч",
                                1,
                            );
                        } else {
                            slider_f64(
                                ui,
                                "Среднее время обслуживания",
                                &mut self.form.mean,
                                0.5..=30.0,
                                " мин",
                                1,
                            );
                            let settings = self.form.settings();
                            ui.label(
                                RichText::new(format!(
                                    "Интенсивность обслуживания μ = {} дет./ч",
                                    format_number(settings.service_rate())
                                ))
                                .small()
                                .color(MUTED),
                            );
                        }
                        ui.label(RichText::new("Распределение длительности").color(MUTED));
                        pick(
                            ui,
                            "duration",
                            &mut self.form.duration,
                            Duration::ALL,
                            Duration::label,
                        );
                        ui.label(RichText::new("Число каналов обслуживания n").color(MUTED));
                        let mut channels = self.form.posts.len();
                        if ui
                            .add(egui::Slider::new(&mut channels, 1..=MAX_CHANNELS))
                            .changed()
                        {
                            self.form.posts.resize_with(channels, PostForm::default);
                        }
                        ui.add_space(2.0);

                        ui.add_space(6.0);
                        ui.separator();
                        ui.label(RichText::new("Очередь").strong());
                        slider_usize(ui, "Вместимость очереди", &mut self.form.capacity, 0..=50);
                        ui.label(RichText::new("Порядок обслуживания очереди").color(MUTED));
                        pick(
                            ui,
                            "discipline",
                            &mut self.form.discipline,
                            Discipline::ALL,
                            Discipline::label,
                        );
                        if self.mode == Mode::Dynamic {
                            let channels = self.form.posts.len() as f64;
                            let start = self.dynamic_form.rate_start
                                / (channels * self.dynamic_form.service_start);
                            let end = self.dynamic_form.rate_end
                                / (channels * self.dynamic_form.service_end);
                            ui.label(
                                RichText::new(format!(
                                    "Загрузка ρ меняется: от {} до {}",
                                    format_number(start),
                                    format_number(end)
                                ))
                                .color(MUTED),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "Загрузка ρ = λ/(nμ) = {}",
                                    format_number(self.form.settings().load())
                                ))
                                .color(MUTED),
                            );
                        }

                        egui::CollapsingHeader::new("Настройка постов")
                            .default_open(false)
                            .show(ui, |ui| {
                                for (index, post) in self.form.posts.iter_mut().enumerate() {
                                    ui.push_id(index, |ui| {
                                        slider_f64(
                                            ui,
                                            &format!("Пост №{} · множитель", index + 1),
                                            &mut post.multiplier,
                                            0.5..=3.0,
                                            "×",
                                            2,
                                        );
                                        egui::ComboBox::from_id_salt("post-mode")
                                            .selected_text(
                                                post.mode.map_or("Общий", Duration::label),
                                            )
                                            .width(177.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut post.mode, None, "Общий");
                                                for &mode in Duration::ALL {
                                                    ui.selectable_value(
                                                        &mut post.mode,
                                                        Some(mode),
                                                        mode.label(),
                                                    );
                                                }
                                            });
                                        ui.add_space(3.0);
                                    });
                                }
                            });

                        if self.mode == Mode::Dynamic {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.label(RichText::new("Динамика интенсивностей").strong());
                            ui.label(
                                RichText::new(
                                    "λ и μ меняются линейно от начала к концу смены. Модель разбивает смену на шаги и на каждом шаге использует текущие значения.",
                                )
                                .small()
                                .color(MUTED),
                            );
                            slider_usize(
                                ui,
                                "Шагов профиля",
                                &mut self.dynamic_form.segments,
                                4..=60,
                            );
                            ui.add_space(3.0);
                        }

                        if self.mode == Mode::Series {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.label(RichText::new("Серия экспериментов").strong());
                            ui.label(
                                RichText::new(
                                    "На графике по λ фиксируется текущая интенсивность обслуживания, на графике по μ — текущая λ. Статистическая оценка λ по постам выводится на странице одиночного прогона.",
                                )
                                .small()
                                .color(MUTED),
                            );
                            ui.label(RichText::new("Показатель на графиках").color(MUTED));
                            pick(
                                ui,
                                "metric",
                                &mut self.metric,
                                Metric::ALL,
                                Metric::label,
                            );
                            slider_usize(
                                ui,
                                "Точек на графике",
                                &mut self.series_form.points,
                                4..=40,
                            );
                            slider_f64(
                                ui,
                                "λ минимум, дет./ч",
                                &mut self.series_form.lambda_min,
                                0.0..=120.0,
                                "",
                                1,
                            );
                            slider_f64(
                                ui,
                                "λ максимум, дет./ч",
                                &mut self.series_form.lambda_max,
                                0.0..=120.0,
                                "",
                                1,
                            );
                            slider_f64(
                                ui,
                                "μ минимум, дет./ч",
                                &mut self.series_form.service_min,
                                0.5..=120.0,
                                "",
                                1,
                            );
                            slider_f64(
                                ui,
                                "μ максимум, дет./ч",
                                &mut self.series_form.service_max,
                                0.5..=120.0,
                                "",
                                1,
                            );
                            ui.add_space(3.0);
                        }

                        ui.add_space(9.0);
                        let caption = match self.mode {
                            Mode::Single => "Запустить прогон",
                            Mode::Series => "Построить графики",
                            Mode::Dynamic => "Запустить динамический прогон",
                        };
                        if ui
                            .add_sized([ui.available_width(), 34.0], primary(caption))
                            .clicked()
                        {
                            match self.mode {
                                Mode::Single => self.start_run(ctx),
                                Mode::Series => self.start_series(ctx),
                                Mode::Dynamic => self.start_dynamic(ctx),
                            }
                        }
                    });
                });
            });
    }

    fn run_page(&mut self, ui: &mut Ui) {
        let Some((run, settings)) = &self.run else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Смена ещё не рассчитана");
                ui.label(
                    RichText::new("Настройте параметры справа и нажмите «Запустить прогон».")
                        .color(MUTED),
                );
            });
            return;
        };
        let service_rate = settings.service_rate();
        let load = settings.load();
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Многоканальная СМО с очередью");
            ui.label(
                RichText::new(
                    "Пропускная способность зависит от интенсивности и статистики входного потока, потока обслуживания, числа каналов и порядка обслуживания очереди.",
                )
                .color(MUTED),
            );
            egui::Grid::new("model_summary")
                .num_columns(2)
                .striped(true)
                .spacing([18.0, 5.0])
                .show(ui, |ui| {
                    summary_row(
                        ui,
                        "Число каналов обслуживания n",
                        settings.channel_count.to_string(),
                    );
                    summary_row(
                        ui,
                        "Интенсивность входного потока λ",
                        format!("{} дет./ч", format_number(settings.rate)),
                    );
                    summary_row(ui, "Статистика входного потока", settings.flow.label());
                    summary_row(
                        ui,
                        "Поток обслуживания",
                        format!(
                            "{}, среднее {} мин",
                            settings.duration.label().to_lowercase(),
                            format_number(settings.mean)
                        ),
                    );
                    summary_row(
                        ui,
                        "Интенсивность обслуживания μ",
                        format!("{} дет./ч в среднем", format_number(service_rate)),
                    );
                    summary_row(
                        ui,
                        "Порядок обслуживания очереди",
                        settings.discipline.label(),
                    );
                    summary_row(
                        ui,
                        "Вместимость очереди",
                        format!("{} мест", settings.capacity),
                    );
                    summary_row(ui, "Загрузка ρ = λ/(nμ)", format_number(load));
                    summary_row(
                        ui,
                        "Длительность смены",
                        format!("{} мин", format_number(settings.shift)),
                    );
                });
        });

        let metrics = &run.metrics;
        let refusal = metrics.refusal.map(|value| value * 100.0);
        let utilization = metrics.utilization * 100.0;

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Пропускная способность системы")
                    .small()
                    .color(MUTED),
            );
            ui.label(
                RichText::new(format!("{} дет./ч", format_number(metrics.throughput)))
                    .monospace()
                    .size(28.0)
                    .color(AMBER),
            );
            ui.label(
                RichText::new(
                    "Фактический выпуск за смену при заданных входном потоке, потоке обслуживания, числе каналов и порядке очереди.",
                )
                .small()
                .color(MUTED),
            );
        });

        ui.add_space(4.0);
        ui.heading("Итоги смены");
        ui.label(
            RichText::new("Сколько деталей прошло через посты и что с ними произошло.")
                .color(MUTED),
        );

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!(
                    "Баланс: поступило {} = проверено {} + отказы {} + осталось {}",
                    metrics.arrived, metrics.completed, metrics.rejected, metrics.remaining
                ))
                .color(MUTED),
            );
            if metrics.arrived > 0 {
                ui.add(
                    egui::ProgressBar::new(metrics.completed as f32 / metrics.arrived as f32).text(
                        format!(
                            "Проверено {} из {} деталей",
                            metrics.completed, metrics.arrived
                        ),
                    ),
                );
            }
        });

        ui.add_space(6.0);
        ui.heading("Статистическое определение λ по постам");
        ui.label(
            RichText::new(
                "Для каждого поста берутся моменты прихода обслуженных им деталей. Средний интервал t_ср даёт оценку λ_i = 60 / t_ср, а график показывает, как накопленная оценка N_i(t) · 60 / t сходится к установившемуся значению.",
            )
            .color(MUTED),
        );

        let input_lines: Vec<Line> = run
            .channels
            .iter()
            .enumerate()
            .filter(|(_, channel)| !channel.input_curve.is_empty())
            .map(|(index, channel)| Line {
                label: format!(
                    "Пост {}: λ ≈ {}",
                    index + 1,
                    display(channel.estimated_input_rate())
                ),
                values: channel.input_curve.clone(),
            })
            .collect();
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            draw_chart(
                ui,
                &input_lines,
                false,
                "Время смены, мин",
                "Оценка λ_i = N_i(t) · 60 / t, дет./ч",
            );
        });

        let estimate_lines = [
            Line {
                label: "λ стат.".into(),
                values: run
                    .channels
                    .iter()
                    .enumerate()
                    .filter_map(|(index, channel)| {
                        channel
                            .estimated_input_rate()
                            .map(|value| ((index + 1) as f64, value))
                    })
                    .collect(),
            },
            Line {
                label: "λ расч.".into(),
                values: (0..run.channels.len())
                    .map(|index| {
                        (
                            (index + 1) as f64,
                            settings.rate * settings.post_input_share(index),
                        )
                    })
                    .collect(),
            },
        ];
        ui.label(
            RichText::new(
                "Сопоставление статистической оценки λ_i^стат со средней расчётной долей потока λ_i^расч.",
            )
            .color(MUTED),
        );
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            draw_chart(ui, &estimate_lines, false, "Номер поста", "λ_i, дет./ч");
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("post_flow")
                .num_columns(10)
                .striped(true)
                .spacing([14.0, 5.0])
                .show(ui, |ui| {
                    for heading in [
                        "Пост",
                        "Множитель",
                        "μ_i, дет./ч",
                        "N_i",
                        "t_ср, мин",
                        "CV",
                        "λ стат., дет./ч",
                        "λ расч., дет./ч",
                        "Выпуск, дет./ч",
                        "Загрузка, %",
                    ] {
                        ui.label(RichText::new(heading).small().color(MUTED));
                    }
                    ui.end_row();
                    for (index, channel) in run.channels.iter().enumerate() {
                        ui.label(format!("№{}", index + 1));
                        ui.label(format_number(settings.channels[index].multiplier));
                        ui.label(format_number(settings.post_service_rate(index)));
                        ui.label(channel.started.to_string());
                        ui.label(channel.input.mean.map_or_else(|| "—".into(), format_number));
                        ui.label(channel.input.cv.map_or_else(|| "—".into(), format_number));
                        ui.label(
                            RichText::new(display(channel.estimated_input_rate()))
                                .strong()
                                .color(AMBER),
                        );
                        ui.label(format_number(
                            settings.rate * settings.post_input_share(index),
                        ));
                        ui.label(format_number(channel.throughput));
                        ui.label(format_number(channel.utilization * 100.0));
                        ui.end_row();
                    }
                });
        });

        ui.add_space(6.0);
        ui.heading("Очередь и ожидание");
        ui.label(
            RichText::new("Как общая очередь и загрузка постов влияют на ожидание.").color(MUTED),
        );
        ui.columns(3, |columns| {
            stat_card(
                &mut columns[0],
                "Доля отказов, %",
                display(refusal),
                "доля отказов среди поступивших",
            );
            stat_card(
                &mut columns[1],
                "Среднее ожидание, мин",
                display(metrics.wait),
                "от прихода до начала проверки",
            );
            stat_card(
                &mut columns[2],
                "P95 ожидания, мин",
                display(metrics.wait_p95),
                "95% деталей ждали не дольше",
            );
        });
        ui.columns(3, |columns| {
            stat_card(
                &mut columns[0],
                "Средняя длина очереди, деталей",
                display(Some(metrics.mean_queue)),
                "среднее по времени за смену",
            );
            stat_card(
                &mut columns[1],
                "Пик очереди, деталей",
                metrics.max_queue.to_string(),
                "максимум одновременно в очереди",
            );
            stat_card(
                &mut columns[2],
                "Средняя загрузка постов, %",
                display(Some(utilization)),
                "доля времени смены, когда посты заняты",
            );
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Очередь в течение смены");
            ui.label(
                RichText::new("Ступень показывает, сколько деталей ждут проверки в этот момент.")
                    .color(MUTED),
            );
            draw_chart(
                ui,
                &self.queue_plot,
                true,
                "Время смены, мин",
                "Деталей в очереди",
            );
        });

        ui.horizontal_wrapped(|ui| {
            ui.heading("Журнал деталей");
            ui.label(
                RichText::new(
                    "Для каждой детали: время прихода, ожидания, начала и конца проверки.",
                )
                .color(MUTED),
            );
        });
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let widths = [58.0, 72.0, 78.0, 72.0, 72.0, 50.0, 68.0, 88.0];
            ui.horizontal(|ui| {
                for (heading, width) in [
                    "Деталь",
                    "Приход, мин",
                    "Ожидание, мин",
                    "Начало, мин",
                    "Конец, мин",
                    "Пост",
                    "Время, мин",
                    "Статус",
                ]
                .into_iter()
                .zip(widths)
                {
                    ui.add_sized(
                        [width, 20.0],
                        egui::Label::new(RichText::new(heading).color(MUTED)).truncate(),
                    );
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("journal")
                .max_height(240.0)
                .show_rows(ui, 23.0, run.records.len(), |ui, range| {
                    for index in range {
                        let record = &run.records[index];
                        let wait = record.start.map(|start| start - record.part.arrival);
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [widths[0], 23.0],
                                egui::Label::new(format!("#{}", record.part.id)),
                            );
                            for (column, value) in [
                                format_number(record.part.arrival),
                                wait.map_or_else(|| "—".into(), format_number),
                                record.start.map_or_else(|| "—".into(), format_number),
                                record.finish.map_or_else(|| "—".into(), format_number),
                                record
                                    .channel
                                    .map_or_else(|| "—".into(), |post| post.to_string()),
                                record.service.map_or_else(|| "—".into(), format_number),
                                record.status().into(),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                ui.add_sized(
                                    [widths[column + 1], 23.0],
                                    egui::Label::new(value).truncate(),
                                );
                            }
                        });
                    }
                });
            if run.records.is_empty() {
                ui.label(RichText::new("За смену детали не поступили.").color(MUTED));
            }
        });
    }

    fn series_page(&mut self, ui: &mut Ui) {
        let Some(series) = &self.series else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Серия экспериментов не рассчитана");
                ui.label(
                    RichText::new(
                        "Задайте диапазоны λ и μ справа, выберите показатель и нажмите «Построить графики».",
                    )
                    .color(MUTED),
                );
            });
            return;
        };
        let metric = self.metric;
        let settings = series.settings;
        let service_rate = settings.service_rate();
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Серия экспериментов");
            ui.label(
                RichText::new(format!(
                    "Графики построены по {} прогонам смены. В серии по λ меняется только λ, в серии по μ — только μ, остальные параметры фиксированы.",
                    series.by_rate.len(),
                ))
                .color(MUTED),
            );
            egui::Grid::new("series_summary")
                .num_columns(2)
                .striped(true)
                .spacing([18.0, 5.0])
                .show(ui, |ui| {
                    summary_row(
                        ui,
                        "Число каналов обслуживания n",
                        settings.channel_count.to_string(),
                    );
                    summary_row(
                        ui,
                        "Интенсивность λ в настройках",
                        format!("{} дет./ч", format_number(settings.rate)),
                    );
                    summary_row(
                        ui,
                        "Интенсивность μ в настройках",
                        format!("{} дет./ч", format_number(service_rate)),
                    );
                    summary_row(ui, "Статистика входного потока", settings.flow.label());
                    summary_row(
                        ui,
                        "Поток обслуживания",
                        format!(
                            "{}, среднее {} мин",
                            settings.duration.label().to_lowercase(),
                            format_number(settings.mean)
                        ),
                    );
                    summary_row(
                        ui,
                        "Порядок обслуживания очереди",
                        settings.discipline.label(),
                    );
                    summary_row(
                        ui,
                        "Вместимость очереди",
                        format!("{} мест", settings.capacity),
                    );
                    summary_row(
                        ui,
                        "Длительность смены",
                        format!("{} мин", format_number(settings.shift)),
                    );
                });
        });

        let lambda_lines = [Line {
            label: String::new(),
            values: series
                .by_rate
                .iter()
                .filter_map(|point| metric.value(&point.metrics).map(|value| (point.x, value)))
                .collect(),
        }];
        let service_lines = [Line {
            label: String::new(),
            values: series
                .by_service
                .iter()
                .filter_map(|point| metric.value(&point.metrics).map(|value| (point.x, value)))
                .collect(),
        }];
        let post_input_lines: Vec<Line> = (0..settings.channel_count)
            .map(|index| Line {
                label: format!("Пост {}", index + 1),
                values: series
                    .by_rate
                    .iter()
                    .filter_map(|point| {
                        point
                            .post_input_rates
                            .get(index)
                            .map(|&value| (point.x, value))
                    })
                    .collect(),
            })
            .collect();

        ui.add_space(4.0);
        ui.heading("Зависимость от интенсивности входного потока");
        ui.label(
            RichText::new(format!(
                "По оси X — λ, дет./ч. Интенсивность обслуживания фиксирована на уровне μ = {} дет./ч.",
                format_number(service_rate)
            ))
            .color(MUTED),
        );
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            draw_chart(
                ui,
                &lambda_lines,
                false,
                "Интенсивность входного потока λ, дет./ч",
                &format!("{}, {}", metric.label(), metric.unit()),
            );
        });

        ui.add_space(4.0);
        ui.heading("Зависимость от интенсивности обслуживания");
        ui.label(
            RichText::new(format!(
                "По оси X — μ, дет./ч. Интенсивность входного потока фиксирована на уровне λ = {} дет./ч.",
                format_number(settings.rate)
            ))
            .color(MUTED),
        );
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            draw_chart(
                ui,
                &service_lines,
                false,
                "Интенсивность обслуживания μ, дет./ч",
                &format!("{}, {}", metric.label(), metric.unit()),
            );
        });

        ui.add_space(4.0);
        ui.heading("Входной поток постов в зависимости от общего λ");
        ui.label(
            RichText::new(format!(
                "По оси X — общий входной поток λ, дет./ч. По оси Y — статистическая оценка входного потока λ_i на каждый пост. Число постов n = {} задаётся в настройках; каждая кривая соответствует одному посту. При одинаковых постах и ρ < 1 выполняется λ_i ≈ λ / n, при разных множителях более быстрый пост получает большую долю потока. При перегрузке кривые выходят на plateau, ограниченный возможностями постов.",
                settings.channel_count
            ))
            .color(MUTED),
        );
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            draw_chart(
                ui,
                &post_input_lines,
                false,
                "Общий входной поток λ, дет./ч",
                "Входной поток поста λ_i, дет./ч",
            );
        });
    }

    fn dynamic_page(&mut self, ui: &mut Ui) {
        let Some(result) = &self.dynamic else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Динамический прогон не рассчитан");
                ui.label(
                    RichText::new(
                        "Выберите режим «Динамические интенсивности», задайте профили λ и μ и запустите прогон.",
                    )
                    .color(MUTED),
                );
            });
            return;
        };
        let run = &result.run;
        let dynamic = &result.dynamic;
        let settings = dynamic.settings;
        let metrics = &run.metrics;
        let refusal = metrics.refusal.map(|value| value * 100.0);
        let utilization = metrics.utilization * 100.0;

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Динамический прогон");
            ui.label(
                RichText::new(
                    "Интенсивности входного потока и обслуживания линейно меняются внутри одной смены.",
                )
                .color(MUTED),
            );
            egui::Grid::new("dynamic_summary")
                .num_columns(2)
                .striped(true)
                .spacing([18.0, 5.0])
                .show(ui, |ui| {
                    summary_row(
                        ui,
                        "Интенсивность λ",
                        format!(
                            "от {} до {} дет./ч",
                            format_number(dynamic.rate.start),
                            format_number(dynamic.rate.end)
                        ),
                    );
                    summary_row(
                        ui,
                        "Интенсивность μ",
                        format!(
                            "от {} до {} дет./ч",
                            format_number(dynamic.service.start),
                            format_number(dynamic.service.end)
                        ),
                    );
                    summary_row(ui, "Шагов профиля", dynamic.segments.to_string());
                    summary_row(
                        ui,
                        "Число каналов обслуживания n",
                        settings.channel_count.to_string(),
                    );
                    summary_row(ui, "Статистика входного потока", settings.flow.label());
                    summary_row(
                        ui,
                        "Распределение длительности",
                        settings.duration.label(),
                    );
                    summary_row(
                        ui,
                        "Порядок обслуживания очереди",
                        settings.discipline.label(),
                    );
                    summary_row(
                        ui,
                        "Вместимость очереди",
                        format!("{} мест", settings.capacity),
                    );
                    summary_row(
                        ui,
                        "Длительность смены",
                        format!("{} мин", format_number(settings.shift)),
                    );
                });
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Пропускная способность системы")
                    .small()
                    .color(MUTED),
            );
            ui.label(
                RichText::new(format!("{} дет./ч", format_number(metrics.throughput)))
                    .monospace()
                    .size(28.0)
                    .color(AMBER),
            );
            ui.label(
                RichText::new(
                    "Фактический выпуск за смену при динамическом изменении интенсивностей.",
                )
                .small()
                .color(MUTED),
            );
        });

        ui.add_space(6.0);
        ui.columns(4, |columns| {
            stat_card(
                &mut columns[0],
                "Поступило, деталей",
                metrics.arrived.to_string(),
                "за смену",
            );
            stat_card(
                &mut columns[1],
                "Проверено, деталей",
                metrics.completed.to_string(),
                "успели пройти посты",
            );
            stat_card(
                &mut columns[2],
                "Отказов, деталей",
                metrics.rejected.to_string(),
                "не поместились в очередь",
            );
            stat_card(
                &mut columns[3],
                "Осталось, деталей",
                metrics.remaining.to_string(),
                "в очереди или на постах",
            );
        });
        ui.columns(3, |columns| {
            stat_card(
                &mut columns[0],
                "Средняя длина очереди",
                display(Some(metrics.mean_queue)),
                "среднее по времени за смену",
            );
            stat_card(
                &mut columns[1],
                "Среднее ожидание, мин",
                display(metrics.wait),
                "от прихода до начала проверки",
            );
            stat_card(
                &mut columns[2],
                "P95 ожидания, мин",
                display(metrics.wait_p95),
                "95% деталей ждали не дольше",
            );
        });
        ui.columns(3, |columns| {
            stat_card(
                &mut columns[0],
                "Пик очереди, деталей",
                metrics.max_queue.to_string(),
                "максимум одновременно в очереди",
            );
            stat_card(
                &mut columns[1],
                "Доля отказов, %",
                display(refusal),
                "среди поступивших деталей",
            );
            stat_card(
                &mut columns[2],
                "Средняя загрузка постов, %",
                display(Some(utilization)),
                "доля времени смены, когда посты заняты",
            );
        });

        let profile = |value: &dyn Fn(f64) -> f64| {
            let mut points = Vec::with_capacity(dynamic.segments * 2);
            for index in 0..dynamic.segments {
                let start = settings.shift * index as f64 / dynamic.segments as f64;
                let end = settings.shift * (index + 1) as f64 / dynamic.segments as f64;
                let sample = value((start + end) / 2.0);
                points.push((start, sample));
                points.push((end, sample));
            }
            points
        };
        let profile_lines = [
            Line {
                label: "λ(t)".into(),
                values: profile(&|time| dynamic.rate.at(time, settings.shift)),
            },
            Line {
                label: "n·μ(t)".into(),
                values: profile(&|time| {
                    settings.channel_count as f64 * dynamic.service.at(time, settings.shift)
                }),
            },
        ];

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Профили интенсивностей");
            ui.label(
                RichText::new(
                    "λ(t) — интенсивность входного потока, n·μ(t) — суммарная интенсивность обслуживания.",
                )
                .color(MUTED),
            );
            draw_chart(
                ui,
                &profile_lines,
                true,
                "Время смены, мин",
                "Интенсивность, дет./ч",
            );
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Очередь в течение смены");
            ui.label(
                RichText::new("Ступень показывает, сколько деталей ждут проверки в этот момент.")
                    .color(MUTED),
            );
            draw_chart(
                ui,
                &self.dynamic_queue_plot,
                true,
                "Время смены, мин",
                "Деталей в очереди",
            );
        });
    }
}

impl eframe::App for WarehouseApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(visuals::PANEL)
                    .inner_margin(egui::Margin::symmetric(16, 9)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("СКЛАДСКОЙ КОНТРОЛЬ")
                            .color(AMBER)
                            .strong()
                            .size(22.0),
                    );
                    ui.separator();
                    ui.label(RichText::new("Многоканальная СМО с очередью").color(MUTED));
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let enabled = self.receiver.is_none();
                    ui.add_enabled_ui(enabled, |ui| mode_tabs(ui, &mut self.mode));
                });
            });
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(visuals::PANEL)
                    .inner_margin(egui::Margin::symmetric(14, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.receiver.is_some() {
                        ui.spinner();
                    }
                    ui.label(RichText::new(&self.status).color(if self.error {
                        Color32::from_rgb(255, 145, 137)
                    } else {
                        MUTED
                    }));
                });
            });
        self.sidebar(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("run_page")
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match self.mode {
                        Mode::Single => self.run_page(ui),
                        Mode::Series => self.series_page(ui),
                        Mode::Dynamic => self.dynamic_page(ui),
                    }
                });
        });
    }
}

impl Default for PostForm {
    fn default() -> Self {
        Self {
            multiplier: 1.0,
            mode: None,
        }
    }
}

fn summary_row(ui: &mut Ui, label: &str, value: impl Into<String>) {
    ui.label(RichText::new(label).color(MUTED));
    ui.label(RichText::new(value).strong());
    ui.end_row();
}

fn stat_card(ui: &mut Ui, title: &str, value: String, hint: &str) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(72.0);
        ui.label(RichText::new(title).small().color(MUTED));
        ui.label(RichText::new(value).monospace().size(20.0).color(AMBER));
        ui.label(RichText::new(hint).small().color(MUTED));
    });
}

fn slider_f64(
    ui: &mut Ui,
    caption: &str,
    value: &mut f64,
    range: RangeInclusive<f64>,
    suffix: &str,
    decimals: usize,
) {
    ui.label(RichText::new(caption).color(MUTED));
    ui.add(
        egui::Slider::new(value, range)
            .suffix(suffix)
            .fixed_decimals(decimals),
    );
    ui.add_space(2.0);
}

fn slider_usize(ui: &mut Ui, caption: &str, value: &mut usize, range: RangeInclusive<usize>) {
    ui.label(RichText::new(caption).color(MUTED));
    ui.add(egui::Slider::new(value, range));
    ui.add_space(2.0);
}

fn slider_u64(ui: &mut Ui, caption: &str, value: &mut u64, range: RangeInclusive<u64>) {
    ui.label(RichText::new(caption).color(MUTED));
    ui.add(egui::Slider::new(value, range));
    ui.add_space(2.0);
}

fn mode_tabs(ui: &mut Ui, selected: &mut Mode) {
    for &mode in Mode::ALL {
        let active = *selected == mode;
        let text = RichText::new(mode.label()).strong().color(if active {
            visuals::DARK_TEXT
        } else {
            MUTED
        });
        let button = egui::Button::new(text)
            .fill(if active { AMBER } else { visuals::BACKGROUND })
            .stroke(egui::Stroke::new(
                1.0_f32,
                if active { AMBER } else { visuals::BORDER },
            ))
            .corner_radius(6);
        if ui.add(button).clicked() {
            *selected = mode;
        }
    }
}

fn pick<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &'static str,
    selected: &mut T,
    options: &[T],
    label: fn(T) -> &'static str,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*selected))
        .width(177.0)
        .show_ui(ui, |ui| {
            for &option in options {
                ui.selectable_value(selected, option, label(option));
            }
        });
}
