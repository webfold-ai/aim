// Grant the seeded admin access to the default workspace.
//
// The email-login flow (apps/backend/src/controllers/emailAuthController.ts) gates on an
// APPROVED row in `non_zero.workspace_join_requests` for the address being logged in. The
// repo's seed creates the workspace but never creates that request, so a correct password
// still lands on 403 "No workspace access".
//
// Written against prisma rather than raw SQL because the model's columns are camelCase
// ("workspaceId") and unquoted identifiers in psql get folded to lowercase.

import { PrismaClient } from '@prisma/client';

const prisma = new PrismaClient();

async function main() {
  const email = process.argv[2] ?? 'admin@xyne.ai';
  const workspace = await prisma.workspace.findFirst({});
  if (!workspace) {
    throw new Error('no workspace found — run the seed first');
  }

  const existing = await prisma.workspaceJoinRequest.findFirst({
    where: { email, status: 'APPROVED' },
  });
  if (existing) {
    console.log(`already approved for workspace ${existing.workspaceId}`);
    return;
  }

  const created = await prisma.workspaceJoinRequest.create({
    data: {
      workspaceId: workspace.id,
      email,
      status: 'APPROVED',
      reviewedAt: new Date(),
      // the model has no @default on these
      createdAt: new Date(),
      updatedAt: new Date(),
    },
  });

  console.log(`approved join request ${created.id} -> workspace ${workspace.name} (${workspace.id})`);
}

main()
  .catch((e) => {
    console.error('FAILED:', e?.message ?? e);
    process.exit(1);
  })
  .finally(() => prisma.$disconnect());