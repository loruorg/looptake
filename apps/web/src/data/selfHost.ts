/** The commands that start a self-hosted server, as the README and the self-host guide give them. */
export const COMPOSE_COMMANDS = [
  'mkdir looptake && cd looptake',
  'curl -O https://raw.githubusercontent.com/looptake/looptake/main/docker-compose.yml',
  'docker compose up -d',
].join('\n');
