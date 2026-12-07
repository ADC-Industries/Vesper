<script lang="ts">
  // The site's users (README "Site"): each with its role and Remove, and Add user. Users sign in
  // at the Full users setup, and can be added at any setup, ready for it. Shown in Site ▸
  // Security (Oriel) and on the admin panel's Users page; the site state from `useSite`.
  import type { SiteRole } from "$protocol";
  import { Button } from "@vesper/ui";
  import { useSite } from "../../site/host";

  const { page: sitePage } = useSite();

  let newUser = $state({ name: "", role: "operator" as SiteRole, password: "" });

  async function addUser() {
    const u = { ...newUser };
    if (!u.name.trim() || u.password.length < 8) return;
    if (await sitePage.act(`Adding ${u.name}`, (s) => s.putUser(u.name.trim(), { role: u.role, password: u.password }), sitePage.loadSecurity))
      newUser = { name: "", role: "operator", password: "" };
  }
  async function removeUser(name: string) {
    if (!(await sitePage.confirm("Remove this user?", `${name} can't sign in to the site any more.`, "Remove"))) return;
    await sitePage.act(`Removing ${name}`, (s) => s.removeUser(name), sitePage.loadSecurity);
  }
</script>

<div class="st-card" data-testid="site-users">
  {#each sitePage.users as u (u.name)}
    <div class="st-row">
      <span class="st-strong user">{u.name}</span>
      <span class="st-meta role">{u.role}</span>
      <span class="st-grow"></span>
      <Button size="sm" onclick={() => removeUser(u.name)}>Remove</Button>
    </div>
  {:else}
    <span class="st-empty">No users yet. The Full users setup needs at least one with the Admin role.</span>
  {/each}
  <div class="st-row add">
    <input type="text" placeholder="User name" aria-label="New user's name" bind:value={newUser.name} />
    <select aria-label="Role" bind:value={newUser.role}>
      <option value="admin">Admin</option><option value="operator">Operator</option><option value="viewer">Viewer</option>
    </select>
    <input type="password" placeholder="Password (8+ characters)" aria-label="Password" autocomplete="new-password" bind:value={newUser.password} />
    <Button size="sm" onclick={addUser} disabled={!newUser.name.trim() || newUser.password.length < 8}>Add user</Button>
  </div>
</div>
{#if sitePage.problems.users}<p class="st-problem">{sitePage.problems.users}</p>{/if}

<style>
  .user {
    min-width: 160px;
  }
  .role {
    text-transform: capitalize;
  }
  .add {
    padding-top: 6px;
    border-top: 1px solid var(--line);
  }
</style>
