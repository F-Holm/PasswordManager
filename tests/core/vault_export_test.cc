#include <gtest/gtest.h>

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <string>
#include <string_view>
#include <vector>

#include "core/core.h"
#include "types/account_fields.h"

namespace {

constexpr std::string_view kPassword = "export password";
constexpr std::string_view kOtherPassword = "a different vault";
constexpr Crypto::KdfParams kTestKdf{
    .memory_kib = 8, .iterations = 1, .parallelism = 1};

// Offsets in the export file (see src/core/src/vault_export.h).
constexpr std::size_t kVersionOffset = 8;
constexpr std::size_t kMemoryOffset = 28;
constexpr std::size_t kIvOffset = 40;
constexpr std::size_t kCiphertextOffset = 68;

AccountPlain MakeAccount(std::string_view description,
                         std::string_view password) {
  AccountPlain account;
  EXPECT_TRUE(SetAccountField(account.description, description));
  EXPECT_TRUE(account.fields.Append(FieldType::kEmail, "Email", "me@x.org"));
  EXPECT_TRUE(account.fields.Append(FieldType::kText, "Password", password));
  return account;
}

std::string_view FieldValue(const AccountPlain& account,
                            std::string_view name) {
  for (std::size_t i = 0; i < account.fields.Size(); ++i) {
    const FieldView field = account.fields.Get(i);
    if (field.name == name) {
      return field.value;
    }
  }
  return {};
}

std::vector<char> ReadFile(const std::string& path) {
  std::ifstream in(path, std::ios::binary);
  return {std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>()};
}

void WriteFile(const std::string& path, const std::vector<char>& bytes) {
  std::ofstream out(path, std::ios::binary | std::ios::trunc);
  out.write(bytes.data(), static_cast<std::streamsize>(bytes.size()));
}

// (description, password) of every account of `core`, in list order.
std::vector<std::pair<std::string, std::string>> Contents(Core& core) {
  std::vector<std::pair<std::string, std::string>> contents;
  EXPECT_EQ(core.LoadIndex(), CoreStatus::kOk);
  for (const AccountEntry& entry : core.Index()) {
    const auto account = core.GetAccount(entry.id);
    EXPECT_TRUE(account.has_value());
    if (account.has_value()) {
      contents.emplace_back(GetAccountField((*account)->description),
                            FieldValue(**account, "Password"));
    }
  }
  return contents;
}

}  // namespace

class VaultExportTest : public ::testing::Test {
 protected:
  const std::string name =
      ::testing::UnitTest::GetInstance()->current_test_info()->name();
  const std::string source_file = "export_test_src_" + name + ".sqlite3";
  const std::string target_file = "export_test_dst_" + name + ".sqlite3";
  const std::string export_file = "export_test_" + name + ".pmvault";

  void SetUp() override {
    RemoveAll();
  }
  void TearDown() override {
    RemoveAll();
  }
  void RemoveAll() const {
    for (const std::string& file :
         {source_file, target_file, export_file, export_file + ".tmp"}) {
      std::remove(file.c_str());
    }
  }

  // Creates the source vault with three accounts and exports it.
  void ExportThreeAccounts() const {
    Core source;
    ASSERT_EQ(source.Create(source_file, kPassword, kTestKdf), CoreStatus::kOk);
    ASSERT_EQ(source.AddAccount(MakeAccount("bank", "pw1")), CoreStatus::kOk);
    ASSERT_EQ(source.AddAccount(MakeAccount("mail", "pw2")), CoreStatus::kOk);
    ASSERT_EQ(source.AddAccount(MakeAccount("shop", "pw3")), CoreStatus::kOk);
    ASSERT_EQ(source.ExportVault(export_file), CoreStatus::kOk);
  }

  // Opens a fresh target vault with a different password in `core`.
  void OpenTarget(Core& core) const {
    ASSERT_EQ(core.Create(target_file, kOtherPassword, kTestKdf),
              CoreStatus::kOk);
  }

  // Imports a tampered copy of the export and expects `status` with
  // nothing imported.
  void ExpectTamperedImportFails(std::size_t offset, CoreStatus status) const {
    std::vector<char> bytes = ReadFile(export_file);
    ASSERT_LT(offset, bytes.size());
    bytes[offset] = static_cast<char>(bytes[offset] ^ 0x01);
    WriteFile(export_file, bytes);

    std::remove(target_file.c_str());
    Core target;
    OpenTarget(target);
    EXPECT_EQ(target.ImportVault(export_file, kPassword), status) << offset;
    EXPECT_EQ(target.Count().value(), 0u) << offset;
  }
};

TEST_F(VaultExportTest, RoundTripIntoAnotherVault) {
  ExportThreeAccounts();
  Core target;
  OpenTarget(target);
  std::size_t count = 0;
  ASSERT_EQ(target.ImportVault(export_file, kPassword, &count),
            CoreStatus::kOk);
  EXPECT_EQ(count, 3u);
  const std::vector<std::pair<std::string, std::string>> expected = {
      {"bank", "pw1"}, {"mail", "pw2"}, {"shop", "pw3"}};
  EXPECT_EQ(Contents(target), expected);

  // Still there after reopening the target with its own password.
  target.Close();
  ASSERT_EQ(target.Unlock(target_file, kOtherPassword), CoreStatus::kOk);
  EXPECT_EQ(Contents(target), expected);
}

TEST_F(VaultExportTest, ImportAppendsAfterExistingAccounts) {
  ExportThreeAccounts();
  Core target;
  OpenTarget(target);
  ASSERT_EQ(target.AddAccount(MakeAccount("mine", "pw0")), CoreStatus::kOk);
  ASSERT_EQ(target.ImportVault(export_file, kPassword), CoreStatus::kOk);
  const std::vector<std::pair<std::string, std::string>> expected = {
      {"mine", "pw0"}, {"bank", "pw1"}, {"mail", "pw2"}, {"shop", "pw3"}};
  EXPECT_EQ(Contents(target), expected);
}

TEST_F(VaultExportTest, EmptyVaultRoundTrips) {
  {
    Core source;
    ASSERT_EQ(source.Create(source_file, kPassword, kTestKdf), CoreStatus::kOk);
    ASSERT_EQ(source.ExportVault(export_file), CoreStatus::kOk);
  }
  Core target;
  OpenTarget(target);
  std::size_t count = 99;
  ASSERT_EQ(target.ImportVault(export_file, kPassword, &count),
            CoreStatus::kOk);
  EXPECT_EQ(count, 0u);
}

TEST_F(VaultExportTest, WrongPasswordImportsNothing) {
  ExportThreeAccounts();
  Core target;
  OpenTarget(target);
  EXPECT_EQ(target.ImportVault(export_file, "not it"),
            CoreStatus::kWrongPassword);
  EXPECT_EQ(target.Count().value(), 0u);
}

TEST_F(VaultExportTest, OldExportStillOpensWithTheOldPassword) {
  ExportThreeAccounts();
  {
    Core source;
    ASSERT_EQ(source.Unlock(source_file, kPassword), CoreStatus::kOk);
    ASSERT_EQ(source.ChangeMasterPassword(kPassword, "newer"), CoreStatus::kOk);
  }
  Core target;
  OpenTarget(target);
  EXPECT_EQ(target.ImportVault(export_file, "newer"),
            CoreStatus::kWrongPassword);
  EXPECT_EQ(target.ImportVault(export_file, kPassword), CoreStatus::kOk);
}

TEST_F(VaultExportTest, TamperedAuthenticatedBytesAreRejected) {
  ExportThreeAccounts();
  const std::vector<char> original = ReadFile(export_file);
  // A byte of the salt, the IV, the ciphertext and the tag.
  for (const std::size_t offset :
       {std::size_t{12}, kIvOffset, kCiphertextOffset + 100,
        original.size() - 1, std::size_t{55}}) {
    WriteFile(export_file, original);
    ExpectTamperedImportFails(offset, CoreStatus::kWrongPassword);
  }
}

TEST_F(VaultExportTest, BadMagicIsCorrupted) {
  ExportThreeAccounts();
  ExpectTamperedImportFails(0, CoreStatus::kCorrupted);
}

TEST_F(VaultExportTest, NewerFormatIsUnsupported) {
  ExportThreeAccounts();
  std::vector<char> bytes = ReadFile(export_file);
  bytes[kVersionOffset] = 2;  // Little-endian u32: version 2.
  WriteFile(export_file, bytes);
  Core target;
  OpenTarget(target);
  EXPECT_EQ(target.ImportVault(export_file, kPassword),
            CoreStatus::kUnsupportedVersion);
}

TEST_F(VaultExportTest, OutOfRangeKdfParamsAreCorrupted) {
  ExportThreeAccounts();
  std::vector<char> bytes = ReadFile(export_file);
  bytes[kMemoryOffset + 3] = 0x10;  // Memory in the GiB range.
  WriteFile(export_file, bytes);
  Core target;
  OpenTarget(target);
  EXPECT_EQ(target.ImportVault(export_file, kPassword), CoreStatus::kCorrupted);
}

TEST_F(VaultExportTest, TruncatedFileIsRejected) {
  ExportThreeAccounts();
  std::vector<char> bytes = ReadFile(export_file);
  Core target;
  OpenTarget(target);

  bytes.resize(bytes.size() - 1);  // Ciphertext cut short: the tag fails.
  WriteFile(export_file, bytes);
  EXPECT_EQ(target.ImportVault(export_file, kPassword),
            CoreStatus::kWrongPassword);

  bytes.resize(kCiphertextOffset - 1);  // Not even a whole header.
  WriteFile(export_file, bytes);
  EXPECT_EQ(target.ImportVault(export_file, kPassword), CoreStatus::kCorrupted);
  EXPECT_EQ(target.Count().value(), 0u);
}

TEST_F(VaultExportTest, MissingFileIsNotFound) {
  Core target;
  OpenTarget(target);
  EXPECT_EQ(target.ImportVault(export_file, kPassword), CoreStatus::kNotFound);
}

TEST_F(VaultExportTest, ExportRefusesToOverwrite) {
  ExportThreeAccounts();
  const std::vector<char> before = ReadFile(export_file);
  Core source;
  ASSERT_EQ(source.Unlock(source_file, kPassword), CoreStatus::kOk);
  EXPECT_EQ(source.ExportVault(export_file), CoreStatus::kAlreadyExists);
  EXPECT_EQ(ReadFile(export_file), before);
}

TEST_F(VaultExportTest, ExportAndImportNeedAnOpenVault) {
  ExportThreeAccounts();
  Core core;
  EXPECT_EQ(core.ExportVault(export_file + "2"), CoreStatus::kLocked);
  EXPECT_EQ(core.ImportVault(export_file, kPassword), CoreStatus::kLocked);

  ASSERT_EQ(core.Unlock(source_file, kPassword), CoreStatus::kOk);
  core.Lock();
  EXPECT_EQ(core.ExportVault(export_file + "2"), CoreStatus::kLocked);
  EXPECT_EQ(core.ImportVault(export_file, kPassword), CoreStatus::kLocked);
  EXPECT_FALSE(std::filesystem::exists(export_file + "2"));
}

TEST_F(VaultExportTest, ExportLeavesNoTemporaryFile) {
  ExportThreeAccounts();
  EXPECT_TRUE(std::filesystem::exists(export_file));
  EXPECT_FALSE(std::filesystem::exists(export_file + ".tmp"));
}
