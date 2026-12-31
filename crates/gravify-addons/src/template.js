export function activate() {
  gravify.commands.register({
    id: "hello",
    title: "Say hello",
    button: "navigation",
    run() {
      gravify.toasts.show({ message: "Hello!" });
    }
  });
}