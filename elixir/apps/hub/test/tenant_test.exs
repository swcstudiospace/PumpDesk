defmodule HubWeb.TenantTest do
  use ExUnit.Case, async: true

  import Phoenix.ConnTest

  @endpoint HubWeb.Endpoint

  defp visit(host, path \\ "/"), do: get(build_conn(), "http://#{host}#{path}")

  test "each subdomain gets its own page" do
    assert html_response(visit("alice.desk.localhost"), 200) =~ "<h1>alice</h1>"
    assert html_response(visit("bob.desk.localhost"), 200) =~ "<h1>bob</h1>"
  end

  test "other hosts are refused" do
    for host <- [
          "desk.localhost",
          "www.desk.localhost",
          "a.b.desk.localhost",
          "alice.example.com",
          "alicedesk.localhost"
        ] do
      assert response(visit(host), 404), "#{host} was served"
    end
  end

  test "the session cookie is host-only" do
    cookie = visit("alice.desk.localhost").resp_cookies["_pumpdesk_hub"]

    assert cookie
    refute Map.has_key?(cookie, :domain)
  end

  test "health answers on any host" do
    assert json_response(visit("desk.localhost", "/healthz"), 200) == %{"status" => "ok"}
  end

  test "an account name is one plain label" do
    assert HubWeb.Tenant.from_host("Alice.desk.localhost", "desk.localhost") == {:ok, "alice"}
    assert HubWeb.Tenant.from_host("-a.desk.localhost", "desk.localhost") == :error
    assert HubWeb.Tenant.from_host("a-.desk.localhost", "desk.localhost") == :error

    for name <- ["a", "ab", "abc", String.duplicate("a", 32)] do
      host = name <> ".desk.localhost"
      assert HubWeb.Tenant.from_host(host, "desk.localhost") == {:ok, name}
    end

    too_long = String.duplicate("a", 33) <> ".desk.localhost"
    assert HubWeb.Tenant.from_host(too_long, "desk.localhost") == :error
  end
end
