// Connects LiveView using the client files served from the dependencies.
const token = document.querySelector("meta[name='csrf-token']").getAttribute("content");
const liveSocket = new window.LiveView.LiveSocket("/live", window.Phoenix.Socket, {
  params: { _csrf_token: token },
});
liveSocket.connect();
