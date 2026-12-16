use crate::{
    Result,
    app::{Action, App, Item, Page, TAB_LABELS, TestView, View},
    bot::Journal,
};
use ratatui::{
    Frame,
    crossterm::{
        event::{
            self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent,
            KeyEventKind, KeyModifiers,
        },
        execute,
    },
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Text},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Tabs, Wrap},
};
use std::{io::stdout, time::Duration};
use tokio::sync::{mpsc, watch};
use zeroize::Zeroizing;

enum Request {
    Select(Item),
    CancelForm,
    Perform(Item, Vec<Zeroizing<String>>),
    Quit,
    Refresh,
}

enum Update {
    PracticeReady(String),
    LocalView(Box<View>),
    EventView(Box<View>),
    MatchDetails(String, Vec<String>),
    MatchEnded(String, Box<View>, String),
    View(Box<View>, String),
    Activity(String),
    Notice(String),
    Exit(String),
}

struct TerminalGuard;
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(stdout(), DisableBracketedPaste);
        ratatui::restore();
    }
}

struct Form {
    item: Item,
    answers: Vec<Zeroizing<String>>,
    input: Zeroizing<String>,
    editing: bool,
}

impl Form {
    fn new(item: Item) -> Self {
        let input = Zeroizing::new(
            item.fields
                .first()
                .map(|field| field.default.clone())
                .unwrap_or_default(),
        );
        Self {
            item,
            input,
            answers: Vec::new(),
            editing: false,
        }
    }

    fn type_text(&mut self, input: &str) {
        if self.item.fields.get(self.answers.len()).is_none() {
            return;
        }
        if !self.editing {
            self.input.clear();
            self.editing = true;
        }
        for c in input
            .chars()
            .filter(|c| !c.is_control())
            .take(8192usize.saturating_sub(self.input.chars().count()))
        {
            self.input.push(c);
        }
    }

    fn next(&mut self) -> bool {
        if self.answers.len() == self.item.fields.len() {
            return true;
        }
        self.answers.push(std::mem::take(&mut self.input));
        if let Some(field) = self.item.fields.get(self.answers.len()) {
            self.input = Zeroizing::new(field.default.clone());
            self.editing = false;
        }
        self.answers.len() == self.item.fields.len() && !self.item.confirm
    }
}

struct Ui {
    view: View,
    selection: ListState,
    form: Option<Form>,
    busy: bool,
    notice: String,
    activity: String,
    log_offset: u16,
}

pub async fn run(starter: Option<std::path::PathBuf>) -> Result<()> {
    run_with_local(starter, None).await
}

pub async fn run_with_local(
    starter: Option<std::path::PathBuf>,
    local: Option<crate::local::Options>,
) -> Result<()> {
    let journal = Journal::default();
    let mut app = App::new(journal.clone(), starter)?;
    if let Some(options) = local {
        app.open_local(options).await?;
    }
    let mut terminal = ratatui::try_init()?;
    let _guard = TerminalGuard;
    execute!(stdout(), EnableBracketedPaste)?;
    let (requests, rx) = mpsc::channel(1);
    let (tx, mut updates) = mpsc::channel(16);
    let (cancel, signal) = watch::channel(false);
    let validation = app.validation.clone();
    let worker = tokio::spawn(worker(app, rx, tx, signal));
    let mut ui = Ui {
        view: View {
            page: Page::Main,
            prompt: None,
            header: "Connecting…".into(),
            details: vec![],
            items: vec![],
            watch_url: None,
        },
        selection: ListState::default().with_selected(Some(0)),
        form: None,
        busy: true,
        notice: String::new(),
        activity: String::new(),
        log_offset: 0,
    };
    let mut frames = tokio::time::interval(Duration::from_millis(65));
    let summary = loop {
        while let Ok(update) = updates.try_recv() {
            match update {
                Update::View(mut view, notice) => {
                    let reset = ui.view.page != view.page;
                    if !reset && let Some(previous) = ui.selection.selected().and_then(|i| ui.view.items.get(i))
                        && let Some(index) = view.items.iter().position(|item| item.label == previous.label) {
                        ui.selection.select(Some(index));
                    }
                    ui.form = view.prompt.take().map(Form::new);
                    ui.view = *view;
                    ui.notice = notice;
                    ui.busy = false;
                    if reset {
                        ui.selection.select(Some(0));
                        ui.log_offset = 0;
                    }
                    ui.clamp_selection();
                }
                Update::EventView(view) => {
                    if ui.view.page == view.page && !ui.busy {
                        ui.update_event_view(*view);
                    }
                }
                Update::LocalView(view) => {
                    if ui.view.page == Page::Local { ui.view = *view; ui.clamp_selection(); }
                }
                Update::MatchDetails(id, details) => {
                    if ui.view.page == Page::RunningMatch(id) {
                        ui.view.details = details;
                    }
                }
                Update::MatchEnded(id, view, summary) => {
                    if ui.form.as_ref().is_some_and(|form| {
                        matches!(&form.item.action, Action::EndMatch(current) if current == &id)
                    }) {
                        ui.form = None;
                    }
                    ui.update_event_view(*view);
                    ui.notice = summary;
                }
                Update::PracticeReady(id) => {
                    if ui.view.page == Page::Practice && ui.form.is_none() && !ui.busy
                        && let Some(index) = ui.view.items.iter().position(|item| matches!(&item.action, Action::WatchPractice(arena) if arena["arenaId"] == id)) {
                        ui.selection.select(Some(index));
                    }
                }
                Update::Activity(message) => ui.activity = message,
                Update::Notice(message) if !ui.busy => ui.notice = message,
                Update::Notice(_) => {}
                Update::Exit(summary) => {
                    drop(_guard);
                    worker.await?;
                    if !summary.is_empty() {
                        println!("{summary}");
                    }
                    return Ok(());
                }
            }
        }
        if worker.is_finished() {
            break "The terminal worker stopped unexpectedly.";
        }
        while event::poll(Duration::ZERO)? {
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    ui.key(key, &requests, &cancel)
                }
                Event::Paste(text) => {
                    if let Some(form) = &mut ui.form {
                        form.type_text(&text);
                    }
                }
                _ => {}
            }
        }
        terminal.draw(|frame| ui.draw(frame, &journal, &validation))?;
        frames.tick().await;
    };
    worker.await?;
    Err(crate::err(summary))
}

async fn worker(
    mut app: App,
    mut rx: mpsc::Receiver<Request>,
    tx: mpsc::Sender<Update>,
    mut cancel: watch::Receiver<bool>,
) {
    let notice = app
        .restore_login()
        .await
        .unwrap_or_else(|error| error.to_string());
    if tx
        .send(Update::View(Box::new(app.view().await), notice))
        .await
        .is_err()
    {
        return;
    }
    let mut interval = tokio::time::interval(Duration::from_millis(100));
    let mut activity = String::new();
    let mut previous_match = None;
    let mut last_event_refresh = tokio::time::Instant::now();
    let mut runner_state = app.journal.status();
    loop {
        tokio::select! {
            request = rx.recv() => {
                let Some(request) = request else { break; };
                let result = match request {
                    Request::Select(item) => app.select(item, &mut cancel).await,
                    Request::CancelForm => {app.cancel_form(); Ok(String::new())}
                    Request::Refresh => Ok(String::new()),
                    Request::Quit => {
                        let _ = app.perform(Action::Quit, &[], &mut cancel).await;
                        let _ = tx.send(Update::Exit(app.quit_summary().await)).await;
                        break;
                    }
                    Request::Perform(item, inputs) => app.submit(item, &inputs, &mut cancel).await,
                };
                let notice = result.unwrap_or_else(|error| {
                    app.account_expired(error.as_ref());
                    error.to_string()
                });
                if tx.send(Update::View(Box::new(app.view().await), notice)).await.is_err() { break; }
                last_event_refresh = tokio::time::Instant::now();
            }
            _ = interval.tick() => {
                if app.poll_local().unwrap_or(false) && tx.send(Update::LocalView(Box::new(app.view().await))).await.is_err() { break; }
                let active_match = app.active_match_id().map(str::to_owned);
                let notice = match app.tick().await {
                    Ok(notice) => notice,
                    Err(error) => {
                        if app.account_expired(error.as_ref()) {
                            if tx.send(Update::View(Box::new(app.view().await), error.to_string())).await.is_err() { break; }
                            None
                        } else { Some(error.to_string()) }
                    },
                };
                let process_changed = notice.is_some();
                if let Some(notice) = notice {
                    app.journal.log(notice.clone());
                    let update = match active_match {
                        Some(id) if app.active_match_id().is_none() =>
                            Update::MatchEnded(id, Box::new(app.cached_view().await), notice),
                        _ => Update::Notice(notice),
                    };
                    if tx.send(update).await.is_err() { break; }
                }
                if let Some(id) = app.take_ready_practice() && tx.send(Update::PracticeReady(id)).await.is_err() { break; }
                let state = app.journal.status();
                if app.tracks_event() && (last_event_refresh.elapsed() >= Duration::from_secs(5) || runner_state != state || process_changed) {
                    let visible = app.shows_event();
                    app.refresh_events().await;
                    if visible || !app.tracks_event() {
                        let view = app.cached_view().await;
                        let update = if view.prompt.is_some() {
                            Update::View(Box::new(view), "Sign in to continue".into())
                        } else { Update::EventView(Box::new(view)) };
                        if tx.send(update).await.is_err() { break; }
                    }
                    last_event_refresh = tokio::time::Instant::now();
                }
                runner_state = state;
                let current_match = app.running_match().map(|(id, details)| (id.to_owned(), details));
                if current_match != previous_match {
                    if let Some((id, details)) = &current_match
                        && tx.send(Update::MatchDetails(id.clone(), details.clone())).await.is_err() { break; }
                    previous_match = current_match;
                }
                let current = app.live_summary();
                if current != activity {
                    activity = current.clone();
                    if tx.send(Update::Activity(current)).await.is_err() { break; }
                }
            }
            result = app.poll_host() => {
                if let Some((id, summary)) = result {
                    app.finish_match(&id, &summary).await;
                    let update = Update::MatchEnded(id, Box::new(app.cached_view().await), summary);
                    if tx.send(update).await.is_err() { break; }
                }
            }
        }
    }
}

impl Ui {
    fn update_event_view(&mut self, view: View) {
        let selection = self
            .selection
            .selected()
            .and_then(|i| self.view.items.get(i))
            .and_then(|old| view.items.iter().position(|item| item.action == old.action))
            .unwrap_or(0);
        self.view = view;
        self.selection.select(Some(selection));
        self.clamp_selection();
    }

    fn send(&mut self, request: Request, tx: &mpsc::Sender<Request>, cancel: &watch::Sender<bool>) {
        let _ = cancel.send(false);
        if tx.try_send(request).is_ok() {
            self.busy = true;
            self.notice.clear();
        }
    }

    fn clamp_selection(&mut self) {
        let count = self.view.items.len();
        let index = self.selection.selected().unwrap_or(0);
        self.selection
            .select(count.checked_sub(1).map(|last| index.min(last)));
    }

    fn key(&mut self, key: KeyEvent, tx: &mpsc::Sender<Request>, cancel: &watch::Sender<bool>) {
        let ctrl_c =
            key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c');
        if self.busy {
            if key.code == KeyCode::Esc || ctrl_c {
                let _ = cancel.send(true);
                self.notice = "Cancellation requested".into();
            }
            return;
        }
        if let Some(form) = &mut self.form {
            match key.code {
                KeyCode::Tab if matches!(form.item.action, Action::Login(_)) => {
                    let signup = matches!(form.item.action, Action::Login(false));
                    let email = form.answers.first().unwrap_or(&form.input);
                    *form = Form::new(Item::auth(signup, email));
                }
                KeyCode::Esc => {
                    self.form = None;
                    self.send(Request::CancelForm, tx, cancel);
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    form.input.clear();
                    form.editing = true;
                }
                KeyCode::Char(_) if ctrl_c => {
                    self.form = None;
                    self.send(Request::CancelForm, tx, cancel);
                }
                KeyCode::Backspace => {
                    form.input.pop();
                    form.editing = true;
                }
                KeyCode::Enter if form.next() => {
                    let form = self.form.take().expect("shown form");
                    self.send(Request::Perform(form.item, form.answers), tx, cancel);
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    form.type_text(&c.to_string())
                }
                _ => {}
            }
            return;
        }
        if key.code == KeyCode::Esc
            && let Page::Test(target, screen) = &self.view.page
        {
            let back = if *screen == TestView::Logs {
                Page::Test(target.clone(), TestView::Results)
            } else {
                target.back()
            };
            self.send(Request::Select(Item::open(back)), tx, cancel);
            return;
        }
        if ctrl_c || key.code == KeyCode::Char('q') {
            self.send(Request::Quit, tx, cancel);
            return;
        }
        if let KeyCode::Char(key @ '1'..='7') = key.code {
            self.send(
                Request::Select(Item::open(Page::TABS[key as usize - '1' as usize].clone())),
                tx,
                cancel,
            );
            return;
        }
        match key.code {
            KeyCode::Left | KeyCode::BackTab => self.send(
                Request::Select(Item::open(
                    Page::TABS[(self.view.page.tab() + Page::TABS.len() - 1) % Page::TABS.len()]
                        .clone(),
                )),
                tx,
                cancel,
            ),
            KeyCode::Right | KeyCode::Tab => self.send(
                Request::Select(Item::open(
                    Page::TABS[(self.view.page.tab() + 1) % Page::TABS.len()].clone(),
                )),
                tx,
                cancel,
            ),
            KeyCode::Up => self.selection.select(Some(
                self.selection.selected().unwrap_or(0).saturating_sub(1),
            )),
            KeyCode::Down => {
                self.selection
                    .select(Some(self.selection.selected().unwrap_or(0) + 1));
                self.clamp_selection();
            }
            KeyCode::PageUp => self.log_offset = self.log_offset.saturating_add(10),
            KeyCode::PageDown => self.log_offset = self.log_offset.saturating_sub(10),
            KeyCode::Char('r') => self.send(Request::Refresh, tx, cancel),
            KeyCode::Char('o') => {
                if let Some(item) = self
                    .view
                    .items
                    .iter()
                    .find(|item| matches!(item.action, Action::EventWatch(..)))
                    .cloned()
                {
                    self.send(Request::Select(item), tx, cancel);
                    return;
                }
                self.notice = match self.view.watch_url.as_deref().map(open_url) {
                    Some(Ok(())) => "Opened the watch link".into(),
                    Some(Err(error)) => format!("Open the displayed URL in your browser. {error}"),
                    None => "Select a Watch action first".into(),
                };
            }
            KeyCode::Enter => {
                if let Some(item) = self
                    .selection
                    .selected()
                    .and_then(|index| self.view.items.get(index))
                    .cloned()
                {
                    self.send(Request::Select(item), tx, cancel);
                }
            }
            _ => {}
        }
    }

    fn draw(
        &mut self,
        frame: &mut Frame,
        journal: &Journal,
        validation: &crate::validation::Report,
    ) {
        let testing = self.busy
            && validation
                .running
                .load(std::sync::atomic::Ordering::Relaxed);
        let form_height = match &self.form {
            Some(form) if form.item.fields.is_empty() => {
                let width = usize::from(frame.area().width.saturating_sub(2).max(1));
                (5 + form.item.label.chars().count().div_ceil(width).min(5)) as u16
            }
            Some(_) => 5,
            None => 0,
        };
        let details_height = (self.view.details.len() as u16)
            .min(7)
            .min(frame.area().height.saturating_sub(13 + form_height));
        let [header, tab, details, body, form, activity, watch, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Length(details_height),
            Constraint::Min(3),
            Constraint::Length(form_height),
            Constraint::Length(2),
            Constraint::Length(u16::from(self.view.watch_url.is_some()) * 2),
            Constraint::Length(1),
        ])
        .margin(1)
        .areas(frame.area());
        frame.render_widget(
            Line::from(vec![
                "Program the Flag  ".into(),
                clean(&self.view.header).into(),
            ])
            .style(Style::new().add_modifier(Modifier::BOLD)),
            header,
        );
        frame.render_widget(
            Tabs::new(
                TAB_LABELS
                    .iter()
                    .enumerate()
                    .map(|(i, label)| format!("{} {label}", i + 1)),
            )
            .padding("", " ")
            .select(self.view.page.tab())
            .highlight_style(Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            tab,
        );
        frame.render_widget(
            Paragraph::new(Text::from(
                self.view
                    .details
                    .iter()
                    .map(|text| detail_line(&self.view.page, text))
                    .collect::<Vec<_>>(),
            )),
            details,
        );
        let title = if self.view.page == Page::Logs {
            "Controls"
        } else {
            "Actions"
        };
        let menu = List::new(
            self.view
                .items
                .iter()
                .map(|item| ListItem::new(clean(&item.label))),
        )
        .block(Block::default().borders(Borders::ALL).title(title))
        .highlight_symbol("› ")
        .highlight_style(Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD));
        if testing
            || matches!(
                self.view.page,
                Page::Test(_, TestView::Results | TestView::Logs)
            )
        {
            let lines_area = if testing {
                body
            } else {
                let [actions, output] = Layout::vertical([
                    Constraint::Length((self.view.items.len() as u16 + 2).min(body.height / 2)),
                    Constraint::Min(1),
                ])
                .areas(body);
                frame.render_stateful_widget(menu, actions, &mut self.selection);
                output
            };
            let logs = !testing && matches!(self.view.page, Page::Test(_, TestView::Logs));
            let (title, mut lines) = if logs {
                ("Test logs", validation.logs.lines())
            } else {
                ("Offline bot validation", validation.lines.lines())
            };
            if !logs {
                let last = lines.pop();
                lines.retain(|line| !line.starts_with("RUN   "));
                lines.extend(last);
            }
            let width = usize::from(lines_area.width.saturating_sub(2).max(1));
            let mut rows = Vec::new();
            for line in lines {
                let color = match line.split_whitespace().next() {
                    Some("PASS") => Color::Green,
                    Some("FAIL" | "Stopped") => Color::Red,
                    Some("WARN") => Color::Yellow,
                    Some("SKIP") => Color::Gray,
                    _ => Color::Reset,
                };
                let chars = clean(&line).chars().collect::<Vec<_>>();
                for chunk in chars.chunks(width) {
                    rows.push(
                        Line::from(chunk.iter().collect::<String>()).style(Style::new().fg(color)),
                    );
                }
            }
            let end = (rows.len() as u16).saturating_sub(lines_area.height.saturating_sub(2));
            self.log_offset = if testing { 0 } else { self.log_offset.min(end) };
            frame.render_widget(
                Paragraph::new(Text::from(rows))
                    .scroll((end - self.log_offset, 0))
                    .block(Block::default().borders(Borders::ALL).title(title)),
                lines_area,
            );
        } else if self.view.page == Page::Logs {
            let actions = (self.view.items.len() as u16 + 2)
                .max(3)
                .min(body.height / 2);
            let [controls, logs] =
                Layout::vertical([Constraint::Length(actions), Constraint::Min(1)]).areas(body);
            frame.render_stateful_widget(menu, controls, &mut self.selection);
            let lines = journal.lines();
            let height = logs.height.saturating_sub(2);
            let scroll = (lines.len() as u16)
                .saturating_sub(height)
                .saturating_sub(self.log_offset);
            frame.render_widget(
                Paragraph::new(lines.join("\n")).scroll((scroll, 0)).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Bot output · PgUp/PgDn"),
                ),
                logs,
            );
        } else {
            frame.render_stateful_widget(menu, body, &mut self.selection);
        }
        if let Some(current) = &self.form {
            let prompt = if let Some(field) = current.item.fields.get(current.answers.len()) {
                let answer = if field.secret {
                    "•".repeat(current.input.chars().count().min(64))
                } else {
                    clean(&current.input)
                };
                format!(
                    "{}  ({}/{})\n› {answer}",
                    field.label,
                    current.answers.len() + 1,
                    current.item.fields.len()
                )
            } else {
                let instruction = "Press Enter to confirm or Esc to cancel.";
                if current.item.fields.is_empty() {
                    format!("{}\n{instruction}", clean(&current.item.label))
                } else {
                    instruction.into()
                }
            };
            frame.render_widget(
                Paragraph::new(prompt).wrap(Wrap { trim: false }).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(if current.item.fields.is_empty() {
                            "Confirm".into()
                        } else {
                            clean(&current.item.label)
                        })
                        .border_style(Style::new().fg(Color::Cyan)),
                ),
                form,
            );
        }
        let live = match journal
            .status()
            .filter(|_| self.activity.contains("Bot running"))
        {
            Some(status) => self
                .activity
                .replace("Bot running", &format!("Bot {status}")),
            None => self.activity.clone(),
        };
        let notice = if testing {
            "Testing… · Esc cancels"
        } else if self.busy && self.notice.is_empty() {
            "Working… · Esc cancels bot builds"
        } else {
            &self.notice
        };
        frame.render_widget(
            Paragraph::new(format!("{}\n{}", clean(&live), clean(notice))),
            activity,
        );
        if let Some(url) = &self.view.watch_url {
            frame.render_widget(
                Paragraph::new(format!("Watch [o]  {}", clean(url))).wrap(Wrap { trim: true }),
                watch,
            );
        }
        let hints = if let Some(Form {
            item:
                Item {
                    action: Action::Login(signup),
                    ..
                },
            ..
        }) = &self.form
        {
            if *signup {
                "Enter Next  ·  Tab Login  ·  Esc Cancel"
            } else {
                "Enter Next  ·  Tab Create a beta account  ·  Esc Cancel"
            }
        } else if self.form.is_some() {
            "Enter Next  ·  Ctrl+U Clear  ·  Esc Cancel"
        } else {
            "←/→ Tabs  ·  ↑/↓ Move  ·  Enter Select  ·  r Refresh  ·  q Quit"
        };
        frame.render_widget(
            Line::from(hints).style(Style::new().fg(Color::Gray)),
            footer,
        );
    }
}

fn detail_line(page: &Page, text: &str) -> Line<'static> {
    if *page == Page::Local
        && let Some(prefix) = text.strip_suffix(" · UNCLAIMED")
    {
        return Line::from(vec![
            format!("{} · ", clean(prefix)).into(),
            ratatui::text::Span::styled(
                "UNCLAIMED",
                Style::new()
                    .fg(Color::Rgb(255, 209, 102))
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
    }
    Line::from(clean(text))
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(8192)
        .collect()
}

pub(super) fn open_url(url: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    let (binary, args) = ("open", vec![url]);
    #[cfg(windows)]
    let (binary, args) = ("rundll32.exe", vec!["url.dll,FileProtocolHandler", url]);
    #[cfg(all(unix, not(target_os = "macos")))]
    let (binary, args) = ("xdg-open", vec![url]);
    let mut process = std::process::Command::new(binary)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = process.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unclaimed_local_slots_highlight_the_status() {
        let open = detail_line(&Page::Local, "Team 123456 · UNCLAIMED");
        assert_eq!(open.to_string(), "Team 123456 · UNCLAIMED");
        assert_eq!(open.spans[0].style.fg, None);
        assert_eq!(open.spans[1].style.fg, Some(Color::Rgb(255, 209, 102)));
        let ready = detail_line(&Page::Local, "Falcons (123456) · Ready");
        assert_eq!(ready.spans[0].style.fg, None);
    }

    #[test]
    fn tournament_refresh_retains_typing_and_selection_when_scores_change() {
        let fixture = Item {
            label: "Semifinal 2 · Terns 0 vs Lynx 0".into(),
            action: Action::Open(Page::Fixture("cup".into(), 2, 1)),
            fields: vec![],
            confirm: false,
        };
        let mut view = View {
            prompt: None,
            page: Page::Fixtures("cup".into()),
            header: String::new(),
            details: vec![],
            items: vec![fixture.clone()],
            watch_url: None,
        };
        let mut form = Form::new(Item::auth(false, ""));
        form.type_text("player@example.org");
        let mut ui = Ui {
            view: view.clone(),
            selection: ListState::default().with_selected(Some(0)),
            form: Some(form),
            busy: false,
            notice: String::new(),
            activity: String::new(),
            log_offset: 0,
        };
        view.items[0].label = "Semifinal 2 · Terns 1 vs Lynx 2".into();
        view.items.insert(0, Item::open(Page::Tournaments));
        ui.update_event_view(view.clone());
        assert_eq!(ui.selection.selected(), Some(1));
        assert_eq!(
            ui.form.as_ref().unwrap().input.as_str(),
            "player@example.org"
        );
        view.items.pop();
        ui.update_event_view(view);
        assert_eq!(ui.selection.selected(), Some(0));
    }

    #[test]
    fn tab_shortcuts_and_arrow_wraparound() {
        let (tx, mut requests) = mpsc::channel(1);
        let (cancel, _) = watch::channel(false);
        let mut ui = Ui {
            view: View {
                prompt: None,
                page: Page::Main,
                header: String::new(),
                details: vec![],
                items: vec![],
                watch_url: None,
            },
            selection: ListState::default(),
            form: None,
            busy: false,
            notice: String::new(),
            activity: String::new(),
            log_offset: 0,
        };
        let mut check = |from: Page, key, expected: Page| {
            ui.view.page = from;
            ui.busy = false;
            ui.key(KeyEvent::new(key, KeyModifiers::NONE), &tx, &cancel);
            assert!(
                matches!(requests.try_recv(), Ok(Request::Select(Item {action: Action::Open(page), ..})) if page == expected)
            );
        };
        for (key, page) in ('1'..='7').zip(Page::TABS) {
            check(Page::Main, KeyCode::Char(key), page);
        }
        check(Page::Main, KeyCode::Left, Page::Logs);
        check(Page::Logs, KeyCode::Right, Page::Main);
        check(
            Page::Tournament("event".into()),
            KeyCode::Tab,
            Page::Profiles,
        );
    }
}
