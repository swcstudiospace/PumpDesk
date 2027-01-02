defmodule PdFleet.Json do
  @moduledoc """
  Minimal JSON codec for the pd-engine line protocol (pd-core-iface/1).

  The fleet ships with no hex dependencies, so the wire codec lives here.
  It covers the protocol's shapes: objects with string keys, arrays,
  strings, integers, booleans and null. Decimals travel as strings on the
  wire (see crates/pd-engine/PROTOCOL.md), so no float support is needed;
  encoding a float raises, decoding one returns an error.
  """

  @spec encode(map()) :: binary()
  def encode(term), do: IO.iodata_to_binary(enc(term))

  defp enc(nil), do: "null"
  defp enc(true), do: "true"
  defp enc(false), do: "false"
  defp enc(v) when is_integer(v), do: Integer.to_string(v)
  defp enc(v) when is_binary(v), do: [?", escape(v), ?"]

  defp enc(v) when is_list(v) do
    [?[, v |> Enum.map(&enc/1) |> Enum.intersperse(?,), ?]]
  end

  defp enc(v) when is_map(v) do
    pairs =
      Enum.map(v, fn {k, val} -> [?", escape(to_string(k)), ?", ?:, enc(val)] end)

    [?{, Enum.intersperse(pairs, ?,), ?}]
  end

  defp escape(s) do
    for <<c <- s>>, into: "" do
      case c do
        ?" -> "\\\""
        ?\\ -> "\\\\"
        ?\n -> "\\n"
        ?\r -> "\\r"
        ?\t -> "\\t"
        c when c < 0x20 -> :io_lib.format("\\u~4.16.0b", [c]) |> IO.iodata_to_binary()
        c -> <<c>>
      end
    end
  end

  @spec decode(binary()) :: {:ok, term()} | {:error, term()}
  def decode(binary) when is_binary(binary) do
    case parse_value(skip_ws(binary)) do
      {:ok, value, rest} ->
        if skip_ws(rest) == "", do: {:ok, value}, else: {:error, :trailing_data}

      {:error, _} = err ->
        err
    end
  end

  defp skip_ws(<<c, rest::binary>>) when c in [?\s, ?\t, ?\n, ?\r], do: skip_ws(rest)
  defp skip_ws(s), do: s

  defp parse_value(<<"{", rest::binary>>), do: parse_object(skip_ws(rest), %{})
  defp parse_value(<<"[", rest::binary>>), do: parse_array(skip_ws(rest), [])
  defp parse_value(<<"\"", rest::binary>>), do: parse_string(rest, "")
  defp parse_value(<<"true", rest::binary>>), do: {:ok, true, rest}
  defp parse_value(<<"false", rest::binary>>), do: {:ok, false, rest}
  defp parse_value(<<"null", rest::binary>>), do: {:ok, nil, rest}

  defp parse_value(<<c, _::binary>> = s) when c == ?- or (c >= ?0 and c <= ?9) do
    parse_number(s)
  end

  defp parse_value(_), do: {:error, :unexpected_token}

  defp parse_object(<<"}", rest::binary>>, acc), do: {:ok, acc, rest}

  defp parse_object(<<"\"", rest::binary>>, acc) do
    with {:ok, key, rest} <- parse_string(rest, ""),
         <<":", rest::binary>> <- skip_ws(rest),
         {:ok, value, rest} <- parse_value(skip_ws(rest)) do
      acc = Map.put(acc, key, value)

      case skip_ws(rest) do
        <<",", rest::binary>> -> parse_object(skip_ws(rest), acc)
        <<"}", rest::binary>> -> {:ok, acc, rest}
        _ -> {:error, :bad_object}
      end
    end
  end

  defp parse_object(_, _), do: {:error, :bad_object}

  defp parse_array(<<"]", rest::binary>>, acc), do: {:ok, Enum.reverse(acc), rest}

  defp parse_array(s, acc) do
    with {:ok, value, rest} <- parse_value(s) do
      case skip_ws(rest) do
        <<",", rest::binary>> -> parse_array(skip_ws(rest), [value | acc])
        <<"]", rest::binary>> -> {:ok, Enum.reverse([value | acc]), rest}
        _ -> {:error, :bad_array}
      end
    end
  end

  defp parse_string(<<"\"", rest::binary>>, acc), do: {:ok, acc, rest}
  defp parse_string(<<"\\\"", rest::binary>>, acc), do: parse_string(rest, acc <> "\"")
  defp parse_string(<<"\\\\", rest::binary>>, acc), do: parse_string(rest, acc <> "\\")
  defp parse_string(<<"\\n", rest::binary>>, acc), do: parse_string(rest, acc <> "\n")
  defp parse_string(<<"\\r", rest::binary>>, acc), do: parse_string(rest, acc <> "\r")
  defp parse_string(<<"\\t", rest::binary>>, acc), do: parse_string(rest, acc <> "\t")
  defp parse_string(<<"\\/", rest::binary>>, acc), do: parse_string(rest, acc <> "/")

  defp parse_string(<<"\\u", hex::binary-size(4), rest::binary>>, acc) do
    case Integer.parse(hex, 16) do
      {cp, ""} -> parse_string(rest, acc <> <<cp::utf8>>)
      _ -> {:error, :bad_unicode_escape}
    end
  end

  defp parse_string(<<c::utf8, rest::binary>>, acc), do: parse_string(rest, acc <> <<c::utf8>>)
  defp parse_string(_, _), do: {:error, :unterminated_string}

  defp parse_number(s) do
    case Regex.run(~r/^-?\d+/, s) do
      [digits] ->
        rest = binary_part(s, byte_size(digits), byte_size(s) - byte_size(digits))

        case rest do
          <<c, _::binary>> when c in [?., ?e, ?E] -> {:error, :float_not_supported}
          _ -> {:ok, String.to_integer(digits), rest}
        end

      _ ->
        {:error, :bad_number}
    end
  end
end
