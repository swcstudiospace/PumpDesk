defmodule HubWeb.ErrorHTML do
  @moduledoc "Plain status text for error pages."

  def render(template, _assigns), do: Phoenix.Controller.status_message_from_template(template)
end
