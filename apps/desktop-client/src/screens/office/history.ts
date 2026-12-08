// The Inspector's History tab (plan P2.9, Desk-Inspector artboard): each line reads
// "Label who · what", as in "Handoff from Omar · SPEC_DELIVERY · API contracts v2" or
// "Approval by you · Approved once · npm install @dnd-kit/core". The daemon writes the "what"
// (`GetTaskHistory`); the label and the "who" come from the event kind and its actor.

const LABELS: Record<string, string> = {
  TaskTransitioned: 'Moved',
  ActivityLogged: 'Activity',
  LedgerEntry: 'Model call',
  HandoffDelivered: 'Handoff',
  TurnFinished: 'Turn',
  ConsultStarted: 'Consult',
  ConsultAnswered: 'Consult',
  ApprovalRequested: 'Approval',
  ApprovalResolved: 'Approval',
  ProgressUpdated: 'Progress',
  ScrumAlert: 'Alert',
  AlertResolved: 'Alert',
  DirectiveRecorded: 'Directive',
  WikiDocUpdated: 'Wiki',
};

/** A short word for an event kind; kinds without one read as words ("Project phase changed"). */
export function historyLabel(kind: string): string {
  const label = LABELS[kind];
  if (label) return label;
  const words = kind.replace(/([a-z0-9])([A-Z])/g, '$1 $2').toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/**
 * Who acted, as the line says it: "by you", "from Omar", or nothing when the agent being
 * inspected or the office itself did it.
 */
export function historyActor(actor: string | null | undefined, inspected: string, nameOf: (agentId: string) => string): string {
  if (!actor || actor === inspected) return '';
  if (actor === 'user' || actor === 'ceo') return 'by you';
  if (actor === 'system' || actor === 'engine') return '';
  // The Scrum Master's checks run as "sam" rather than under an agent id.
  if (actor === 'sam') return 'from Sam';
  return `from ${nameOf(actor)}`;
}
