import { describe, expect, it } from 'vitest';
import type { WikiDoc } from '../../protocol';
import { defaultPath, docMeta, docName, firstDoc, libraryGroups, ownerName, pathError, shelfOf, statusTone } from './model';

const NOW = Date.UTC(2026, 11, 6, 14, 30, 0);

function doc(id: string, path: string, extra: Partial<WikiDoc> = {}): WikiDoc {
  return {
    id,
    project_id: 'prj_1',
    path,
    title: path,
    group: 'PINNED',
    pinned: true,
    status_kind: 'NEUTRAL',
    status_text: 'Current',
    owner_agent_id: 'agt_nora',
    current_rev: 'v1',
    updated_at: NOW - 60_000,
    ...extra,
  };
}

describe('library shelves', () => {
  const docs = [
    doc('prd', 'docs/PRD.md', { title: 'Product requirements' }),
    doc('api', 'docs/API_CONTRACTS.md', { title: 'API contracts', status_kind: 'DRAFT' }),
    doc('tokens', 'src/web/styles/tokens.css', { group: 'DESIGN', pinned: false, title: 'Design tokens' }),
    doc('log', 'docs/DECISION_LOG.md', { group: 'DECISIONS', title: 'Decision log' }),
    doc('old', 'docs/OLD.md', { group: 'PINNED', pinned: false, title: 'Old notes' }),
  ];

  it('puts each document on its shelf, by file name', () => {
    const groups = libraryGroups(docs);
    expect(groups.map((g) => [g.key, g.docs.map((d) => d.id)])).toEqual([
      ['PINNED', ['api', 'prd']],
      ['DESIGN', ['tokens']],
      ['DECISIONS', ['log']],
      ['OTHER', ['old']],
    ]);
    expect(firstDoc(groups)?.id).toBe('api');
  });

  it('never lists an unpinned document under pinned', () => {
    expect(shelfOf({ group: 'PINNED', pinned: false })).toBe('OTHER');
    expect(shelfOf({ group: 'DECISIONS', pinned: true })).toBe('DECISIONS');
  });

  it('filters by title and path, dropping empty shelves', () => {
    expect(libraryGroups(docs, 'tokens').map((g) => g.key)).toEqual(['DESIGN']);
    expect(libraryGroups(docs, 'requirements')[0].docs[0].id).toBe('prd');
    expect(libraryGroups(docs, 'nothing like it')).toEqual([]);
    expect(firstDoc([])).toBeNull();
  });

  it('names documents and their authors', () => {
    expect(docName('docs/security/SECURITY_POLICY.md')).toBe('SECURITY_POLICY.md');
    expect(docName('notes.md')).toBe('notes.md');
    const agents = { agt_nora: { name: 'Nora' } };
    expect(ownerName('agt_nora', agents)).toBe('Nora');
    expect(ownerName('user', agents)).toBe('You');
    expect(ownerName(null, agents)).toBe('The office');
    expect(ownerName('agt_gone', agents)).toBe('A former employee');
    expect(docMeta(docs[0], agents, NOW)).toMatch(/^v1 · Nora · \d\d:\d\d$/);
  });

  it('colours the status pill by kind', () => {
    expect(statusTone('APPROVED')).toBe('done');
    expect(statusTone('GATE_APPROVED')).toBe('decision');
    expect(statusTone('DRAFT')).toBe('waiting');
    expect(statusTone('NEUTRAL')).toBe('neutral');
  });
});

describe('adding a document', () => {
  it('suggests a path like the team’s own docs', () => {
    expect(defaultPath('Release checklist')).toBe('docs/RELEASE_CHECKLIST.md');
    expect(defaultPath('  API v2: errors!  ')).toBe('docs/API_V2_ERRORS.md');
    expect(defaultPath('')).toBe('docs/NOTES.md');
  });

  it('keeps the path inside the workspace', () => {
    expect(pathError('docs/NOTES.md')).toBeNull();
    expect(pathError('docs\\design\\flows.md')).toBeNull();
    expect(pathError('')).toMatch(/^Give the document a path/);
    expect(pathError('/etc/passwd.md')).toMatch(/inside the workspace/);
    expect(pathError('C:/Users/me/notes.md')).toMatch(/inside the workspace/);
    expect(pathError('docs/../../secret.md')).toBe('The path cannot leave the workspace.');
    expect(pathError('docs/')).toBe('End the path with a file name.');
    expect(pathError('docs/NOTES')).toMatch(/extension/);
    expect(pathError('.git/config.md')).toBe('That path is protected.');
    expect(pathError('.env.local')).toBe('That path is protected.');
  });
});
