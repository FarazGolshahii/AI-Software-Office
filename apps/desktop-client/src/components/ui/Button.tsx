import { splitProps, Show, type JSX } from 'solid-js';
import { Icon } from '../../design/Icon';
import type { IconName } from '../../design/icons';

export type ButtonVariant =
  | 'primary'
  | 'strong'
  | 'secondary'
  | 'ghost'
  | 'decision'
  | 'danger'
  | 'danger-ghost'
  | 'decision-outline'
  | 'plain';
export type ButtonSize = 'xs' | 'sm' | 'md' | 'lg';

export interface ButtonProps extends Omit<JSX.ButtonHTMLAttributes<HTMLButtonElement>, 'type'> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconName;
  /** Icon after the label. */
  trailingIcon?: IconName;
  /** Shows a spinner and blocks clicks. */
  busy?: boolean;
  block?: boolean;
  type?: 'button' | 'submit' | 'reset';
}

export function buttonClass(variant: ButtonVariant = 'secondary', size: ButtonSize = 'md', extra?: string): string {
  return ['btn', `btn--${variant}`, size !== 'md' ? `btn--${size}` : '', extra ?? ''].filter(Boolean).join(' ');
}

/** DS-Components buttons: 32 / 36 / 40 px, radius 8, one focus ring. */
export function Button(props: ButtonProps) {
  const [local, rest] = splitProps(props, ['variant', 'size', 'icon', 'trailingIcon', 'busy', 'block', 'class', 'children', 'type', 'disabled']);
  return (
    <button
      {...rest}
      type={local.type ?? 'button'}
      class={buttonClass(local.variant, local.size, `${local.block ? 'btn--block ' : ''}${local.class ?? ''}`)}
      disabled={local.disabled}
      aria-busy={local.busy ? 'true' : undefined}
      onClick={(e) => {
        if (local.busy) {
          e.preventDefault();
          return;
        }
        const h = rest.onClick;
        if (typeof h === 'function') (h as (e: MouseEvent) => void)(e);
      }}
    >
      <Show when={local.busy} fallback={local.icon && <Icon name={local.icon} size={16} />}>
        <span class="spin" aria-hidden="true" />
      </Show>
      {local.children}
      {local.trailingIcon && <Icon name={local.trailingIcon} size={16} />}
    </button>
  );
}

export interface IconButtonProps extends Omit<JSX.ButtonHTMLAttributes<HTMLButtonElement>, 'type' | 'children'> {
  icon: IconName;
  /** Accessible name: icon buttons always carry one. */
  label: string;
  variant?: ButtonVariant;
  size?: ButtonSize;
  iconSize?: 16 | 20 | 24;
  pressed?: boolean;
}

export function IconButton(props: IconButtonProps) {
  const [local, rest] = splitProps(props, ['icon', 'label', 'variant', 'size', 'iconSize', 'class', 'pressed']);
  return (
    <button
      {...rest}
      type="button"
      aria-label={local.label}
      title={local.label}
      aria-pressed={local.pressed === undefined ? undefined : local.pressed ? 'true' : 'false'}
      class={buttonClass(local.variant ?? 'plain', local.size, `btn--icon ${local.class ?? ''}`)}
    >
      <Icon name={local.icon} size={local.iconSize ?? 16} />
    </button>
  );
}

/** A low-emphasis inline action that reads as a link. */
export function LinkButton(props: JSX.ButtonHTMLAttributes<HTMLButtonElement> & { muted?: boolean }) {
  const [local, rest] = splitProps(props, ['muted', 'class']);
  return <button {...rest} type="button" class={`link${local.muted ? ' link--muted' : ''} ${local.class ?? ''}`} />;
}
