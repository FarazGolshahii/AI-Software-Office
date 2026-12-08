import { Show, type JSX } from 'solid-js';
import { Icon } from '../../design/Icon';
import { money } from '../../lib/format';
import type { GaugeView } from '../../stores/selectors';
import { Meter, type MeterTone } from '../ui/Feedback';

/** The top bar's 212 px cost ticker in its six states (TopBar artboard). */
export function BudgetGauge(props: { gauge: GaugeView; href?: string; onClick?: (e: MouseEvent) => void }) {
  const g = () => props.gauge;
  // Named by its own figures (WCAG 2.5.3), with "Budget" before them and the meter after.
  return (
    <a class="gauge" href={props.href ?? '#/costs'} onClick={(e) => props.onClick?.(e)}>
      <Icon name="budget" size={16} />
      <span class="visually-hidden">Budget: </span>
      <span class="gauge__body">
        <span class="gauge__line">
          <span>
            <strong class="num-mono" style={{ 'font-family': 'var(--font-ui)' }}>
              {money(g().spent)}
            </strong>
            <span class="of"> / {money(g().limit)}</span>
          </span>
          <span class="gauge__note" data-tone={g().noteTone}>
            {g().note}
          </span>
        </span>
        <Meter value={g().pct} tone={g().meter} thin />
      </span>
      <span class="visually-hidden">. {g().hint}</span>
    </a>
  );
}

/** StatTile (DS-Product): label, figure, unit, one line of context, optional meter. */
export function StatTile(props: {
  label: JSX.Element;
  figure: JSX.Element;
  unit?: JSX.Element;
  context?: JSX.Element;
  contextTone?: 'default' | 'success' | 'warning' | 'error';
  meter?: { value: number; tone?: MeterTone };
  class?: string;
  style?: JSX.CSSProperties;
  children?: JSX.Element;
}) {
  return (
    <div class={`stat ${props.class ?? ''}`} style={props.style}>
      <span class="stat__label">{props.label}</span>
      <span class="stat__figure">
        {props.figure}
        <Show when={props.unit}>
          <span class="stat__unit">{props.unit}</span>
        </Show>
      </span>
      <Show when={props.meter}>{(m) => <Meter value={m().value} tone={m().tone} />}</Show>
      <Show when={props.context}>
        <span class="stat__context" data-tone={props.contextTone ?? 'default'}>
          {props.context}
        </span>
      </Show>
      {props.children}
    </div>
  );
}
