defmodule PdFleet.NoLivePathTest do
  use ExUnit.Case, async: false

  defp repo_root do
    Path.expand("../../..", __DIR__)
  end

  test "the delivered tree passes the no-live-path check" do
    assert PdFleet.NoLivePath.scan(repo_root()) == []
    assert PdFleet.NoLivePath.check(repo_root()) == :ok
    assert PdFleet.NoLivePath.check!(repo_root()) == :ok
  end

  test "the checker flags a fixture tree carrying a forbidden name" do
    root =
      Path.join(
        System.tmp_dir!(),
        "pd_fleet_nolive_fixture_#{System.unique_integer([:positive])}"
      )

    lib = Path.join(root, "apps/pd_fleet/lib")
    File.mkdir_p!(lib)

    # The forbidden name is assembled so this test file does not
    # itself spell it in a scanned tree (tests are not scanned, but
    # the fixture must carry the real assembled name).
    forbidden = "live_" <> "order"

    File.write!(
      Path.join(lib, "bad_module.ex"),
      "defmodule Bad do\n  # routes to a #{forbidden} adapter\nend\n"
    )

    hits = PdFleet.NoLivePath.scan(root)
    assert Enum.any?(hits, &(&1.name == forbidden))

    assert {:error, _} = PdFleet.NoLivePath.check(root)

    assert_raise RuntimeError, ~r/no-live-path check failed/, fn ->
      PdFleet.NoLivePath.check!(root)
    end

    File.rm_rf!(root)
  end
end
