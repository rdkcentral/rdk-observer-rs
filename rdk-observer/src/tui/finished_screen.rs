//! Finished processes screen

use super::common::{
    ACCENT_STYLE, BORDER_STYLE, HEADER_STYLE, HOTKEY_STYLE, PROCESS_KERNEL_STYLE,
    PROCESS_USERSPACE_STYLE, SELECTED_ROW_STYLE, ScrollDirection, ScrollableTableState,
    SearchState, UNAVAILABLE_STYLE, UNAVAILABLE_VALUE, common_controls, format_bytes,
    format_percent, metric_cell, mouse_scroll_direction, process_cpu_utilization,
    process_proportional_memory, process_resident_memory, process_type, process_virtual_memory,
    render_scrollable_table,
};
use crossterm::event::{KeyCode, MouseEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table};
use rdk_observer_core::process_registry::RegisteredProcess;
use rdk_observer_core::runtime::RuntimeContext;

////////////////////////////////////////////////////////////////////////////////
pub const CONTROLS_HEIGHT: u16 = 3;

const TABLE_WIDTHS: [Constraint; 9] = [
    Constraint::Length(8),  // PID
    Constraint::Min(24),    // COMMAND
    Constraint::Length(12), // TYPE
    Constraint::Length(12), // EXIT
    Constraint::Length(10), // CPU
    Constraint::Length(14), // VIRT
    Constraint::Length(14), // RSS
    Constraint::Length(14), // PSS
    Constraint::Length(16), // START TIME
];

const EXIT_SUCCESS_STYLE: Style = Style::new().fg(Color::Green);
const EXIT_FAILURE_STYLE: Style = Style::new().fg(Color::Yellow);
const EXIT_SIGNAL_STYLE: Style = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);

////////////////////////////////////////////////////////////////////////////////
#[derive(Default)]
pub struct FinishedScreen {
    table: ScrollableTableState,
    search: SearchState,
}

impl FinishedScreen {
    ////////////////////////////////////////////////////////////////////////////////
    /// Handle finished screen keys
    pub fn handle_key_event(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up => self.table.scroll(ScrollDirection::Up),
            KeyCode::Down => self.table.scroll(ScrollDirection::Down),
            _ => {}
        }
    }

    pub fn handle_search_event(&mut self, code: KeyCode) -> bool {
        if self.search.is_editing() {
            match code {
                KeyCode::Char(ch) => {
                    self.search.input_char(ch);
                }
                KeyCode::Backspace => self.search.backspace(),
                KeyCode::Enter => {
                    self.search.confirm();
                    self.table.reset_selection();
                }
                KeyCode::Esc => {
                    self.search.handle_esc();
                }
                _ => {}
            }
            return true;
        }

        match code {
            KeyCode::Char(ch) if self.search.input_char(ch) => return true,
            KeyCode::Esc if self.search.handle_esc() => {
                self.table.reset_selection();
                return true;
            }
            _ => false,
        }
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Handle finished table mouse scrolling
    pub fn handle_mouse_event(&mut self, event: MouseEvent) -> bool {
        let Some(direction) = mouse_scroll_direction(event) else {
            return false;
        };
        if !self.table.contains(event) {
            return false;
        }

        self.table.scroll(direction);
        true
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Draw finished processes and controls
    pub fn render(
        &mut self,
        frame: &mut Frame<'_>,
        content_area: Rect,
        controls_area: Rect,
        context: &RuntimeContext,
    ) {
        // registry history is oldest first, show the newest first
        let mut processes = context.process_registry.get_finished_snapshot();
        processes.retain(|process| self.search.matches(process.command()));

        let rows = processes.iter().rev().map(render_finished_row);
        let table = Table::new(rows, TABLE_WIDTHS)
            .header(
                Row::new([
                    Cell::from(Line::from("PID").right_aligned()),
                    Cell::from("COMMAND"),
                    Cell::from("TYPE"),
                    Cell::from("EXIT"),
                    Cell::from(Line::from("CPU").right_aligned()),
                    Cell::from(Line::from("VIRT").right_aligned()),
                    Cell::from(Line::from("RSS").right_aligned()),
                    Cell::from(Line::from("PSS").right_aligned()),
                    Cell::from(Line::from("START TIME").right_aligned()),
                ])
                .style(HEADER_STYLE),
            )
            .block(
                Block::default()
                    .title(format!(" FINISHED PROCESSES: {} ", processes.len()))
                    .title_style(ACCENT_STYLE)
                    .title(self.search.title_line())
                    .borders(Borders::ALL)
                    .border_style(BORDER_STYLE),
            )
            .row_highlight_style(SELECTED_ROW_STYLE)
            .column_spacing(2);

        render_scrollable_table(frame, content_area, table, &mut self.table, processes.len());
        self.render_controls(frame, controls_area);
    }

    ////////////////////////////////////////////////////////////////////////////////
    /// Draw finished screen controls
    fn render_controls(&self, frame: &mut Frame<'_>, area: Rect) {
        let mut controls_inner = common_controls();
        controls_inner.extend([
            Span::styled("[ ↑ / ↓ / Wheel ]", HOTKEY_STYLE),
            Span::raw(" Scroll"),
        ]);

        let controls = Paragraph::new(Line::from(controls_inner)).block(
            Block::default()
                .title(Span::styled(" CONTROLS ", ACCENT_STYLE))
                .borders(Borders::ALL)
                .border_style(BORDER_STYLE),
        );

        frame.render_widget(controls, area);
    }
}

////////////////////////////////////////////////////////////////////////////////
fn render_finished_row(process: &RegisteredProcess) -> Row<'_> {
    let process_type_style = if process.kernel_thread() {
        PROCESS_KERNEL_STYLE
    } else {
        PROCESS_USERSPACE_STYLE
    };

    Row::new([
        Cell::from(Line::from(process.key().pid.to_string()).right_aligned()),
        Cell::from(process.command()),
        Cell::from(process_type(process)).style(process_type_style),
        render_exit_cell(process.exit_result),
        metric_cell(format_percent(process_cpu_utilization(process))),
        metric_cell(format_bytes(process_virtual_memory(process))),
        metric_cell(format_bytes(process_resident_memory(process))),
        metric_cell(format_bytes(process_proportional_memory(process))),
        metric_cell(Some(process.key().start_time.to_string())),
    ])
}

////////////////////////////////////////////////////////////////////////////////
fn render_exit_cell(exit_result: Option<Result<u32, u32>>) -> Cell<'static> {
    match exit_result {
        Some(Ok(0)) => Cell::from("code 0").style(EXIT_SUCCESS_STYLE),
        Some(Ok(code)) => Cell::from(format!("code {code}")).style(EXIT_FAILURE_STYLE),
        Some(Err(signal)) => Cell::from(format!("signal {signal}")).style(EXIT_SIGNAL_STYLE),
        None => Cell::from(UNAVAILABLE_VALUE).style(UNAVAILABLE_STYLE),
    }
}
