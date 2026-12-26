import { test, expect } from './fixtures.mjs';

const everyScopeButDictation = ['metadata', 'settings_write', 'context_write', 'library_write', 'destructive', 'diagnostics', 'provider_calls', 'credentials', 'integrations'];

for (const [button, scopes] of [['Allow all except dictation', everyScopeButDictation], ['Allow selected', ['metadata']]]) {
  test(`${button} approves agent access with the expected permissions`, async ({ page }) => {
    // The session bridge withholds approval commands, so answer only those here.
    await page.evaluate(async () => {
      const { sessionInvoke } = await import('/src/lib/devSession.ts');
      window.__agentResponses = [];
      window.__TAURI_INTERNALS__ = {
        async invoke(command, args) {
          if (command === 'agent_pending_request') return window.__agentResponses.length ? null : { code: 'A1B2C3D4E5F6', id: 'synthetic-request', persistent: true };
          if (command === 'agent_respond') { window.__agentResponses.push(args); return null; }
          return sessionInvoke(command, args);
        },
      };
    });
    // This button only exists in dev sessions, and it floats over everything, so on a phone it covers the dialog's own.
    await page.addStyleTag({ content: '.dev-session-launcher { display: none !important; }' });
    const dialog = page.getByRole('dialog', { name: 'Allow agent access?' });
    await expect(dialog).toContainText('until you remove it in Settings, Integrations');
    await expect(dialog).toContainText('A1B2C3D4E5F6');
    await expect(dialog).toContainText('not Verenu itself');
    await expect(dialog.getByRole('button', { name: 'Deny' })).toBeFocused();
    await expect(dialog.getByRole('switch')).toHaveCount(11);
    for (const action of await dialog.locator('.ui-modal-actions button').all()) await expect(action).toBeInViewport({ ratio: 1 });
    const card = await dialog.boundingBox();
    const deny = await dialog.getByRole('button', { name: 'Deny', exact: true }).boundingBox();
    expect(deny.x).toBeGreaterThanOrEqual(card.x);
    await dialog.getByRole('button', { name: button, exact: true }).click();
    await expect(dialog).toBeHidden();
    expect(await page.evaluate(() => window.__agentResponses)).toEqual([{ id: 'synthetic-request', approve: true, scopes }]);
  });
}
