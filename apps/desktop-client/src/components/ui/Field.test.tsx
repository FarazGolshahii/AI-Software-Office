// @vitest-environment jsdom
import { render } from '@solidjs/testing-library';
import { createSignal } from 'solid-js';
import { describe, expect, it } from 'vitest';
import { Field, TextInput } from './Field';

describe('Field', () => {
  it('keeps the control while an error comes and goes', () => {
    const [error, setError] = createSignal<string | null>(null);
    const { container } = render(() => (
      <Field label="Name" id="t-name" error={error()} hint="Shown on the desk">
        {(f) => <TextInput id={f.id} aria-describedby={f.describedBy} invalid={f.invalid} />}
      </Field>
    ));
    const input = container.querySelector('input')!;
    expect(input.getAttribute('aria-describedby')).toBe('t-name-hint');
    expect(input.getAttribute('aria-invalid')).toBeNull();

    // Typing a taken name: the error shows up on the same input, so the caret stays put.
    setError('Nora already works here; pick another name.');
    expect(container.querySelector('input')).toBe(input);
    expect(input.getAttribute('aria-invalid')).toBe('true');
    expect(input.getAttribute('aria-describedby')).toBe('t-name-err');
    expect(container.querySelector('#t-name-err')?.textContent).toContain('already works here');
    expect(container.querySelector('#t-name-hint')).toBeNull();

    setError(null);
    expect(container.querySelector('input')).toBe(input);
    expect(input.getAttribute('aria-invalid')).toBeNull();
    expect(input.getAttribute('aria-describedby')).toBe('t-name-hint');
    expect(container.querySelector('#t-name-hint')?.textContent).toBe('Shown on the desk');
  });

  it('describes the control by nothing when there is no hint or error', () => {
    const { container } = render(() => <Field label="Title">{(f) => <TextInput id={f.id} aria-describedby={f.describedBy} />}</Field>);
    const input = container.querySelector('input')!;
    expect(input.id).toMatch(/^f-/);
    expect(container.querySelector('label')?.getAttribute('for')).toBe(input.id);
    expect(input.hasAttribute('aria-describedby')).toBe(false);
  });
});
