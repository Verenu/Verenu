import fs from 'node:fs/promises';
import { connect } from './connect.mjs';

export const accessFile = process.env.VERENU_SESSION_ACCESS_FILE;
if (!accessFile) throw new Error('Set VERENU_SESSION_ACCESS_FILE to the private access.json produced by npm run dev:session. These tests require a real running Rust session.');
export const access = JSON.parse(await fs.readFile(accessFile, 'utf8'));
export const { base, request, invoke } = connect(access);
