// Where the demo's chats ran: each folder with its repository's address. The
// storefront's earlier address, the billing service's worktrees and two
// folders without a repository give the projects pages something to gather.

/** A folder a demo chat ran in, and its repository's address (empty for none). */
export interface Place {
  readonly path: string;
  readonly repository: string;
}
export const places = {
  storefront: {
    path: "/home/sam/code/storefront",
    repository: "https://github.com/harbor-goods/storefront.git",
  },
  billing: {
    path: "/home/sam/code/billing-service",
    repository: "https://github.com/harbor-goods/billing-service.git",
  },
  mobile: {
    path: "/home/sam/code/mobile-app",
    repository: "https://github.com/harbor-goods/mobile-app.git",
  },
  infra: {
    path: "/home/sam/code/infra",
    repository: "https://github.com/harbor-goods/infra.git",
  },
  // The storefront before it moved to harbor-goods: Ragabond joined the address.
  storefrontEarlier: {
    path: "/home/sam/code/storefront",
    repository: "https://github.com/sam/storefront.git",
  },
  // Worktrees of the billing service, beside one another.
  billingRefunds: {
    path: "/home/sam/code/billing-worktrees/refund-rounding",
    repository: "https://github.com/harbor-goods/billing-service.git",
  },
  billingTables: {
    path: "/home/sam/code/billing-worktrees/rename-tables",
    repository: "https://github.com/harbor-goods/billing-service.git",
  },
  // Folders without a repository: one named as a project, one in none.
  runbooks: { path: "/srv/runbooks", repository: "" },
  scratch: { path: "/home/sam/scratch/sign-in-debug", repository: "" },
} satisfies Record<string, Place>;
