import { For, Show } from 'solid-js';
import type { OfficeData } from '../../data/state';
import { agentName } from '../../stores/selectors';
import type { DefectReport, DefectSeverity, Handoff } from '../../protocol';
import { Initial } from './Agent';

const SEVERITY_WORD: Record<DefectSeverity, string> = { LOW: 'Low', MEDIUM: 'Medium', HIGH: 'High', CRITICAL: 'Critical' };

function where(file: string, range: string | null): string {
  return range ? `${file} · lines ${range.replace('-', '–')}` : file;
}

/** The defect block inside a failure-loop alert (Alerts artboard). */
export function DefectBlock(props: { report: DefectReport; from: string }) {
  const issue = () => props.report.blocking_issues[0];
  return (
    <div
      style={{
        'border-radius': '8px',
        background: 'var(--surface-subtle)',
        border: '1px solid var(--border)',
        padding: '10px 12px',
        display: 'flex',
        'flex-direction': 'column',
        gap: '6px',
        'font-size': '12px',
        'line-height': '17px',
      }}
    >
      <div class="row row--between">
        <span style={{ 'font-weight': 600 }}>Defect report · {props.from}</span>
        <span style={{ 'font-weight': 600, color: 'var(--error-ink)' }}>Severity {SEVERITY_WORD[props.report.severity].toLowerCase()}</span>
      </div>
      <Show when={issue()}>
        {(i) => (
          <>
            <span class="num-mono" style={{ 'font-size': '11.5px', color: 'var(--ink-secondary)' }}>
              {where(i().file, i().line_range)}
            </span>
            <span>{i().issue}</span>
            <Show when={i().expected_fix}>
              <span style={{ color: 'var(--ink-secondary)' }}>
                <strong style={{ 'font-weight': 600, color: 'var(--ink)' }}>Expected fix</strong> · {i().expected_fix}
              </span>
            </Show>
          </>
        )}
      </Show>
      <Show when={props.report.blocking_issues.length > 1}>
        <span style={{ color: 'var(--ink-secondary)' }}>+ {props.report.blocking_issues.length - 1} more issue(s)</span>
      </Show>
      <Show when={props.report.reproduction_command}>
        <span class="num-mono" style={{ 'font-size': '11.5px', color: 'var(--ink-secondary)' }}>
          {props.report.reproduction_command}
        </span>
      </Show>
    </div>
  );
}

/** DefectReport (DS-Product): severity, who sent it back, the issue, the fix and the repro. */
export function DefectReportView(props: { report: DefectReport; fromName: string; toName: string; rework?: string; wash?: boolean }) {
  return (
    <div class={`defect${props.wash ? ' defect--wash' : ''}`}>
      <span class="row">
        <span class="tag tag--sm tag--error" style={{ 'font-weight': 700 }}>
          {SEVERITY_WORD[props.report.severity]}
        </span>
        <span style={{ 'font-weight': 600 }}>
          {props.fromName} → {props.toName}
        </span>
        <Show when={props.rework}>
          <span class="grow num-mono" style={{ 'text-align': 'right', 'font-size': '11.5px', color: 'var(--error-ink)' }}>
            {props.rework}
          </span>
        </Show>
      </span>
      <For each={props.report.blocking_issues}>
        {(i) => (
          <>
            <span class="num-mono" style={{ 'font-size': '11.5px', color: 'var(--ink-secondary)' }}>
              {where(i.file, i.line_range)}
            </span>
            <span>{i.issue}</span>
            <Show when={i.expected_fix}>
              <span style={{ color: 'var(--ink-secondary)' }}>
                <strong style={{ 'font-weight': 600, color: 'var(--ink)' }}>Expected fix</strong> · {i.expected_fix}
              </span>
            </Show>
          </>
        )}
      </For>
      <Show when={props.report.reproduction_command}>
        <code class="code-block">{props.report.reproduction_command}</code>
      </Show>
    </div>
  );
}

const ACTION_LETTER = { CREATED: 'A', MODIFIED: 'M', DELETED: 'D' } as const;

/** HandoffPacket (DS-Product): what travels between desks. */
export function HandoffPacketView(props: { handoff: Handoff; data: OfficeData }) {
  const h = () => props.handoff;
  const from = () => (h().from_agent_id ? props.data.agents[h().from_agent_id!] : undefined);
  const to = () => (h().to_agent_id ? props.data.agents[h().to_agent_id!] : undefined);
  const task = () => props.data.tasks[h().task_id];
  const ev = () => h().packet.verification_evidence;
  const passed = () => ev()?.exit_code === 0;
  return (
    <div class="packet">
      <div class="packet__head">
        <Initial name={from()?.name ?? agentName(props.data, h().from_agent_id)} tint={from()?.avatar_tint ?? 'var(--surface-muted)'} />
        <svg width="16" height="10" viewBox="0 0 28 10" aria-hidden="true">
          <path d="M1 5H22" stroke="var(--ink-secondary)" stroke-width="2" stroke-linecap="round" />
          <path d="M21 1.5 26 5 21 8.5Z" fill="var(--ink-secondary)" />
        </svg>
        <Initial name={to()?.name ?? 'You'} tint={to()?.avatar_tint ?? 'var(--surface-muted)'} />
        <span class="grow" style={{ 'font-size': '12.5px', 'font-weight': 600 }}>
          {h().handoff_type.replace(/_/g, ' ').toLowerCase().replace(/^./, (c) => c.toUpperCase())}
          {task() ? ` · ${task()!.key}` : ''}
        </span>
        <Show when={ev()}>
          <span class={`tag tag--sm ${passed() ? 'tag--done' : 'tag--error'}`}>{passed() ? 'Tests pass' : 'Tests fail'}</span>
        </Show>
      </div>
      <div class="packet__body">
        <span>{h().packet.executive_summary || h().summary}</span>
        <Show when={h().packet.artifacts_modified.length}>
          <span class="packet__files">
            <For each={h().packet.artifacts_modified.slice(0, 8)}>
              {(f) => (
                <span>
                  {ACTION_LETTER[f.action]} {f.path}
                </span>
              )}
            </For>
          </span>
        </Show>
        <Show when={ev()}>
          {(e) => (
            <span class="num-mono" style={{ 'font-size': '11.5px', color: passed() ? 'var(--idle-ink)' : 'var(--error-ink)' }}>
              {e().commands_executed.join(' && ') || 'tests'} · exit {e().exit_code ?? '?'}
              {e().summary ? ` · ${e().summary}` : ''}
            </span>
          )}
        </Show>
        <For each={h().packet.open_questions_for_next_agent}>
          {(q) => <span style={{ color: 'var(--ink-secondary)' }}>Open question: {q}</span>}
        </For>
      </div>
    </div>
  );
}
