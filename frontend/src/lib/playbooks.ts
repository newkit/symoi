/** Same playbook text, ignoring line endings and trailing whitespace (like the backend). */
export function sameText(a: string, b: string): boolean {
  const norm = (s: string) =>
    s
      .replace(/\r\n/g, "\n")
      .split("\n")
      .map((l) => l.trimEnd())
      .join("\n")
      .trim();
  return norm(a) === norm(b);
}

/** Starting point for a custom playbook ("Insert example"). */
export const CUSTOM_PLAYBOOK_EXAMPLE = `---
# Custom Symoi task. Write a JSON object to {{ output_file }} on the controller.
# Optional keys: status (ok | warning | critical) and message.
- name: Check that a service is running
  hosts: all
  gather_facts: false
  vars:
    service: sshd
  tasks:
    - name: Query the service state
      ansible.builtin.command: systemctl is-active {{ service }}
      register: state
      changed_when: false
      failed_when: false

    - name: Write result
      ansible.builtin.copy:
        content: >-
          {{ {'service': service, 'state': state.stdout,
              'status': 'ok' if state.stdout == 'active' else 'critical',
              'message': service ~ ' is ' ~ state.stdout} | to_json }}
        dest: "{{ output_file }}"
        mode: "0600"
      delegate_to: localhost
      become: false
`;
