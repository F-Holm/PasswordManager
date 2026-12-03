#include "core/core_interface.h"

#include <gtest/gtest.h>

#include <array>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <string_view>

#include "crypto/crypto.h"
#include "db/db.h"
#include "types/account_size.h"

extern "C" int CoreCHeaderSmokeTest(void);

namespace {

constexpr char kPassword[] = "correct horse battery staple";
constexpr std::size_t kPasswordSize = sizeof(kPassword) - 1;
constexpr CoreKdfParams kTestKdf{
    .memory_kib = 8, .iterations = 1, .parallelism = 1};

struct DraftDeleter {
  void operator()(CoreAccountDraft* draft) const noexcept {
    CoreDraftFree(draft);
  }
};
using Draft = std::unique_ptr<CoreAccountDraft, DraftDeleter>;

// A draft with `description` and one text field "Password" = `password`.
Draft MakeDraft(std::string_view description, std::string_view password) {
  Draft draft(CoreDraftNew());
  EXPECT_NE(draft, nullptr);
  EXPECT_EQ(CoreDraftSetDescription(draft.get(), description.data(),
                                    description.size()),
            kCoreOk);
  EXPECT_EQ(CoreDraftAddField(draft.get(), kCoreFieldText, "Password", 8,
                              password.data(), password.size()),
            kCoreOk);
  return draft;
}

struct Field {
  CoreFieldType type = 0;
  std::string name;
  std::string value;
};

// Reads the `index`-th field of the account loaded in `session` the way a
// C caller would: first the size, then the value.
Field ReadField(const CoreSession* session, std::size_t index) {
  Field field;
  std::array<char, kCoreFieldNameSize> name{};
  std::size_t size = 0;
  const CoreResult probe = CoreGetAccountField(session, index, &field.type,
                                               name.data(), nullptr, 0, &size);
  EXPECT_EQ(probe, size == 0 ? kCoreOk : kCoreBufferTooSmall);
  std::string value(size, '\0');
  EXPECT_EQ(CoreGetAccountField(session, index, &field.type, name.data(),
                                value.data(), value.size(), &size),
            kCoreOk);
  field.name.assign(name.data(), strnlen(name.data(), name.size()));
  field.value = value;
  return field;
}

}  // namespace

class CoreInterfaceTest : public ::testing::Test {
 protected:
  const std::string test_file =
      std::string("core_interface_test_") +
      ::testing::UnitTest::GetInstance()->current_test_info()->name() +
      ".sqlite3";
  CoreSession* session = nullptr;

  void SetUp() override {
    std::remove(test_file.c_str());
    session = CoreNew();
    ASSERT_NE(session, nullptr);
  }

  void TearDown() override {
    CoreFree(session);
    std::remove(test_file.c_str());
  }

  // Id of the account at `position` in the vault file, or -1 if there is
  // none, read through a separate connection so it has no effect on the
  // Core under test. Lets the tests speak in positions.
  [[nodiscard]] std::int64_t IdAt(std::int64_t position) const {
    DB db;
    if (!db.Open(test_file, DB::OpenMode::kExistingOnly)) {
      return -1;
    }
    const auto index = db.GetAllIndex();
    if (index.has_value()) {
      for (const AccountIndex& entry : *index) {
        if (entry.position == position) {
          return entry.id;
        }
      }
    }
    return -1;
  }

  CoreResult Open() const {
    return CoreCreate(session, test_file.c_str(), kPassword, kPasswordSize,
                      &kTestKdf);
  }
};

TEST_F(CoreInterfaceTest, FieldSizesMatchAccountLayout) {
  EXPECT_EQ(sizeof(CoreAccountHeader::description), AccountSize::kDescription);
  EXPECT_EQ(kCoreFieldNameSize, AccountSize::kFieldName);
  EXPECT_EQ(kCoreMaxFieldValueSize, AccountSize::kMaxFieldValue);
}

TEST_F(CoreInterfaceTest, HeaderCompilesAndWorksFromC) {
  EXPECT_EQ(CoreCHeaderSmokeTest(), 0);
}

TEST_F(CoreInterfaceTest, ResultNames) {
  EXPECT_STREQ(CoreResultName(kCoreOk), "ok");
  EXPECT_STREQ(CoreResultName(kCoreBusy), "busy");
  EXPECT_STREQ(CoreResultName(kCoreCorrupted), "corrupted");
  EXPECT_STREQ(CoreResultName(kCoreBufferTooSmall), "buffer too small");
  EXPECT_STREQ(CoreResultName(kCoreUnsupportedVersion), "unsupported version");
  EXPECT_STREQ(CoreResultName(12345), "unknown");
}

TEST_F(CoreInterfaceTest, NewSessionIsNotOpen) {
  EXPECT_FALSE(CoreIsOpen(session));
}

TEST_F(CoreInterfaceTest, DefaultKdfParamsMatchCore) {
  const CoreKdfParams params = CoreDefaultKdfParams();
  EXPECT_EQ(params.memory_kib, Crypto::kDefaultKdfParams.memory_kib);
  EXPECT_EQ(params.iterations, Crypto::kDefaultKdfParams.iterations);
  EXPECT_EQ(params.parallelism, Crypto::kDefaultKdfParams.parallelism);
}

TEST_F(CoreInterfaceTest, CreateAndUnlockRejectNullArguments) {
  const char* path = test_file.c_str();
  EXPECT_EQ(CoreCreate(nullptr, path, kPassword, kPasswordSize, &kTestKdf),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreCreate(session, nullptr, kPassword, kPasswordSize, &kTestKdf),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreCreate(session, path, nullptr, kPasswordSize, &kTestKdf),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreUnlock(nullptr, path, kPassword, kPasswordSize),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreUnlock(session, nullptr, kPassword, kPasswordSize),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreUnlock(session, path, nullptr, kPasswordSize),
            kCoreInvalidArgument);
}

TEST_F(CoreInterfaceTest, CreateRejectsEmptyPasswordAndBadParams) {
  EXPECT_EQ(CoreCreate(session, test_file.c_str(), kPassword, 0, &kTestKdf),
            kCoreInvalidArgument);
  const CoreKdfParams bad{.memory_kib = 1, .iterations = 1, .parallelism = 1};
  EXPECT_EQ(
      CoreCreate(session, test_file.c_str(), kPassword, kPasswordSize, &bad),
      kCoreInvalidArgument);
}

TEST_F(CoreInterfaceTest, CreateFailsForUnreachablePath) {
  EXPECT_EQ(CoreCreate(session, "/nonexistent_dir_xyz/vault.sqlite3", kPassword,
                       kPasswordSize, &kTestKdf),
            kCoreError);
}

TEST_F(CoreInterfaceTest, CreateTwiceReportsAlreadyExists) {
  ASSERT_EQ(Open(), kCoreOk);
  EXPECT_EQ(Open(), kCoreAlreadyExists);
}

TEST_F(CoreInterfaceTest, UnlockChecksThePassword) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft account = MakeDraft("d", "s3cr3t");
  ASSERT_EQ(CoreAddAccount(session, account.get(), nullptr), kCoreOk);
  CoreClose(session);

  EXPECT_EQ(CoreUnlock(session, test_file.c_str(), "nope", 4),
            kCoreWrongPassword);
  EXPECT_FALSE(CoreIsOpen(session));

  // The password does not need to be NUL-terminated.
  const std::string padded = std::string(kPassword) + "trailing garbage";
  ASSERT_EQ(
      CoreUnlock(session, test_file.c_str(), padded.data(), kPasswordSize),
      kCoreOk);
  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, IdAt(0), &fetched), kCoreOk);
  EXPECT_EQ(ReadField(session, 0).value, "s3cr3t");
}

TEST_F(CoreInterfaceTest, UnlockMissingVaultReportsNotFound) {
  EXPECT_EQ(CoreUnlock(session, test_file.c_str(), kPassword, kPasswordSize),
            kCoreNotFound);
}

TEST_F(CoreInterfaceTest, OpenAndCloseRoundTrip) {
  ASSERT_EQ(Open(), kCoreOk);
  EXPECT_TRUE(CoreIsOpen(session));

  CoreClose(session);
  EXPECT_FALSE(CoreIsOpen(session));

  // The session can be reused after closing.
  ASSERT_EQ(CoreUnlock(session, test_file.c_str(), kPassword, kPasswordSize),
            kCoreOk);
  EXPECT_TRUE(CoreIsOpen(session));
}

TEST_F(CoreInterfaceTest, NullSessionCallsFailSafely) {
  CoreFree(nullptr);
  CoreClose(nullptr);
  EXPECT_FALSE(CoreIsOpen(nullptr));
  const Draft account = MakeDraft("d", "p");
  EXPECT_EQ(CoreAddAccount(nullptr, account.get(), nullptr),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreEditAccount(nullptr, 0, kCoreAnyRevision, account.get()),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreRemoveAccount(nullptr, 0), kCoreInvalidArgument);
  EXPECT_EQ(CoreReorderAccount(nullptr, 0, 1), kCoreInvalidArgument);
  std::size_t count = 0;
  EXPECT_EQ(CoreLoadIndex(nullptr, &count), kCoreInvalidArgument);
  CoreAccountEntry entry{};
  EXPECT_EQ(CoreGetIndexEntry(nullptr, 0, &entry), kCoreInvalidArgument);
  CoreAccountHeader out{};
  EXPECT_EQ(CoreGetAccount(nullptr, 0, &out), kCoreInvalidArgument);
  CoreClearIndex(nullptr);
  CoreClearAccount(nullptr);
}

TEST_F(CoreInterfaceTest, NullOutputPointersAreRejected) {
  ASSERT_EQ(Open(), kCoreOk);
  EXPECT_EQ(CoreAddAccount(session, nullptr, nullptr), kCoreInvalidArgument);
  EXPECT_EQ(CoreEditAccount(session, IdAt(0), kCoreAnyRevision, nullptr),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreLoadIndex(session, nullptr), kCoreInvalidArgument);
  EXPECT_EQ(CoreGetIndexEntry(session, 0, nullptr), kCoreInvalidArgument);
  EXPECT_EQ(CoreGetAccount(session, IdAt(0), nullptr), kCoreInvalidArgument);
}

TEST_F(CoreInterfaceTest, OperationsReportLockedWhenNotOpen) {
  const Draft account = MakeDraft("d", "p");
  EXPECT_EQ(CoreAddAccount(session, account.get(), nullptr), kCoreLocked);
  std::size_t count = 0;
  EXPECT_EQ(CoreLoadIndex(session, &count), kCoreLocked);
  CoreAccountHeader out{};
  EXPECT_EQ(CoreGetAccount(session, IdAt(0), &out), kCoreLocked);
}

TEST_F(CoreInterfaceTest, AddAndGetAccountRoundTrip) {
  ASSERT_EQ(Open(), kCoreOk);

  const Draft draft(CoreDraftNew());
  ASSERT_NE(draft, nullptr);
  ASSERT_EQ(CoreDraftSetDescription(draft.get(), "My Bank", 7), kCoreOk);
  ASSERT_EQ(CoreDraftAddField(draft.get(), kCoreFieldEmail, "Email", 5,
                              "me@example.com", 14),
            kCoreOk);
  ASSERT_EQ(CoreDraftAddField(draft.get(), kCoreFieldText, "Password", 8,
                              "s3cr3t", 6),
            kCoreOk);
  ASSERT_EQ(CoreDraftAddField(draft.get(), kCoreFieldNote, "Notes", 5,
                              "line 1\nline 2", 13),
            kCoreOk);
  ASSERT_EQ(
      CoreDraftAddField(draft.get(), kCoreFieldText, "Empty", 5, nullptr, 0),
      kCoreOk);
  std::int64_t id = -1;
  ASSERT_EQ(CoreAddAccount(session, draft.get(), &id), kCoreOk);

  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, id, &fetched), kCoreOk);
  EXPECT_STREQ(fetched.description, "My Bank");
  EXPECT_EQ(fetched.revision, 0);
  ASSERT_EQ(fetched.field_count, 4u);

  const Field email = ReadField(session, 0);
  EXPECT_EQ(email.type, kCoreFieldEmail);
  EXPECT_EQ(email.name, "Email");
  EXPECT_EQ(email.value, "me@example.com");
  const Field password = ReadField(session, 1);
  EXPECT_EQ(password.type, kCoreFieldText);
  EXPECT_EQ(password.name, "Password");
  EXPECT_EQ(password.value, "s3cr3t");
  const Field notes = ReadField(session, 2);
  EXPECT_EQ(notes.type, kCoreFieldNote);
  EXPECT_EQ(notes.value, "line 1\nline 2");
  const Field empty = ReadField(session, 3);
  EXPECT_EQ(empty.name, "Empty");
  EXPECT_EQ(empty.value, "");
}

TEST_F(CoreInterfaceTest, AccountWithoutFields) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft draft(CoreDraftNew());
  ASSERT_EQ(CoreDraftSetDescription(draft.get(), "only a description", 18),
            kCoreOk);
  std::int64_t id = -1;
  ASSERT_EQ(CoreAddAccount(session, draft.get(), &id), kCoreOk);

  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, id, &fetched), kCoreOk);
  EXPECT_EQ(fetched.field_count, 0u);
  CoreFieldType type = 0;
  std::array<char, kCoreFieldNameSize> name{};
  std::size_t size = 0;
  EXPECT_EQ(
      CoreGetAccountField(session, 0, &type, name.data(), nullptr, 0, &size),
      kCoreNotFound);
}

TEST_F(CoreInterfaceTest, GetAccountFieldReportsTheSizeItNeeds) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft draft = MakeDraft("d", "a longer password");
  std::int64_t id = -1;
  ASSERT_EQ(CoreAddAccount(session, draft.get(), &id), kCoreOk);
  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, id, &fetched), kCoreOk);

  CoreFieldType type = 0;
  std::array<char, kCoreFieldNameSize> name{};
  std::array<char, 4> small{'?', '?', '?', '?'};
  std::size_t size = 0;
  EXPECT_EQ(CoreGetAccountField(session, 0, &type, name.data(), small.data(),
                                small.size(), &size),
            kCoreBufferTooSmall);
  EXPECT_EQ(size, 17u);
  // Nothing but the size is written then.
  EXPECT_EQ(small[0], '?');
  EXPECT_EQ(name[0], '\0');

  EXPECT_EQ(
      CoreGetAccountField(session, 0, &type, name.data(), nullptr, 1, &size),
      kCoreInvalidArgument);
  EXPECT_EQ(
      CoreGetAccountField(session, 0, nullptr, name.data(), nullptr, 0, &size),
      kCoreInvalidArgument);
  EXPECT_EQ(CoreGetAccountField(session, 0, &type, nullptr, nullptr, 0, &size),
            kCoreInvalidArgument);
  EXPECT_EQ(
      CoreGetAccountField(session, 0, &type, name.data(), nullptr, 0, nullptr),
      kCoreInvalidArgument);
  EXPECT_EQ(
      CoreGetAccountField(nullptr, 0, &type, name.data(), nullptr, 0, &size),
      kCoreInvalidArgument);
  EXPECT_EQ(
      CoreGetAccountField(session, 1, &type, name.data(), nullptr, 0, &size),
      kCoreNotFound);

  CoreClearAccount(session);
  EXPECT_EQ(
      CoreGetAccountField(session, 0, &type, name.data(), nullptr, 0, &size),
      kCoreNotFound);
}

TEST_F(CoreInterfaceTest, FullLengthNameIsNotNulTerminated) {
  ASSERT_EQ(Open(), kCoreOk);
  const std::string long_name(kCoreFieldNameSize, 'n');
  const Draft draft(CoreDraftNew());
  ASSERT_EQ(CoreDraftAddField(draft.get(), kCoreFieldText, long_name.data(),
                              long_name.size(), "v", 1),
            kCoreOk);
  std::int64_t id = -1;
  ASSERT_EQ(CoreAddAccount(session, draft.get(), &id), kCoreOk);
  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, id, &fetched), kCoreOk);
  EXPECT_EQ(ReadField(session, 0).name, long_name);
}

TEST_F(CoreInterfaceTest, UnknownFieldTypesAreKept) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft draft(CoreDraftNew());
  ASSERT_EQ(CoreDraftAddField(draft.get(), 200, "Future", 6, "x", 1), kCoreOk);
  std::int64_t id = -1;
  ASSERT_EQ(CoreAddAccount(session, draft.get(), &id), kCoreOk);
  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, id, &fetched), kCoreOk);
  EXPECT_EQ(ReadField(session, 0).type, 200);
}

TEST_F(CoreInterfaceTest, DraftRejectsInvalidInput) {
  const Draft draft(CoreDraftNew());
  ASSERT_NE(draft, nullptr);

  const std::string long_description(kCoreDescriptionSize + 1, 'd');
  EXPECT_EQ(CoreDraftSetDescription(draft.get(), long_description.data(),
                                    long_description.size()),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreDraftSetDescription(draft.get(), nullptr, 1),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreDraftSetDescription(draft.get(), nullptr, 0), kCoreOk);
  EXPECT_EQ(CoreDraftSetDescription(nullptr, "d", 1), kCoreInvalidArgument);

  const std::string long_name(kCoreFieldNameSize + 1, 'n');
  EXPECT_EQ(CoreDraftAddField(draft.get(), kCoreFieldText, long_name.data(),
                              long_name.size(), "v", 1),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreDraftAddField(draft.get(), kCoreFieldText, "a\0b", 3, "v", 1),
            kCoreInvalidArgument);
  const std::string long_value(kCoreMaxFieldValueSize + 1, 'v');
  EXPECT_EQ(CoreDraftAddField(draft.get(), kCoreFieldNote, "n", 1,
                              long_value.data(), long_value.size()),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreDraftAddField(draft.get(), kCoreFieldText, nullptr, 1, "v", 1),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreDraftAddField(draft.get(), kCoreFieldText, "n", 1, nullptr, 1),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreDraftAddField(nullptr, kCoreFieldText, "n", 1, "v", 1),
            kCoreInvalidArgument);

  CoreDraftClear(nullptr);
  CoreDraftFree(nullptr);
}

TEST_F(CoreInterfaceTest, ClearedDraftCanBeReused) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft draft = MakeDraft("first", "p1");
  CoreDraftClear(draft.get());
  ASSERT_EQ(CoreDraftSetDescription(draft.get(), "second", 6), kCoreOk);
  std::int64_t id = -1;
  ASSERT_EQ(CoreAddAccount(session, draft.get(), &id), kCoreOk);

  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, id, &fetched), kCoreOk);
  EXPECT_STREQ(fetched.description, "second");
  EXPECT_EQ(fetched.field_count, 0u);
}

TEST_F(CoreInterfaceTest, GetAccountReportsNotFoundForMissingPosition) {
  ASSERT_EQ(Open(), kCoreOk);

  CoreAccountHeader fetched{};
  EXPECT_EQ(CoreGetAccount(session, IdAt(0), &fetched), kCoreNotFound);
}

TEST_F(CoreInterfaceTest, EditAndRemoveAccount) {
  ASSERT_EQ(Open(), kCoreOk);

  const Draft original = MakeDraft("old", "p");
  ASSERT_EQ(CoreAddAccount(session, original.get(), nullptr), kCoreOk);

  const Draft edited = MakeDraft("new", "p");
  ASSERT_EQ(CoreEditAccount(session, IdAt(0), kCoreAnyRevision, edited.get()),
            kCoreOk);

  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, IdAt(0), &fetched), kCoreOk);
  EXPECT_STREQ(fetched.description, "new");

  ASSERT_EQ(CoreRemoveAccount(session, IdAt(0)), kCoreOk);
  EXPECT_EQ(CoreGetAccount(session, IdAt(0), &fetched), kCoreNotFound);
  EXPECT_EQ(CoreRemoveAccount(session, IdAt(0)), kCoreNotFound);
}

TEST_F(CoreInterfaceTest, ReorderAccounts) {
  ASSERT_EQ(Open(), kCoreOk);

  const Draft a = MakeDraft("a", "p");
  const Draft b = MakeDraft("b", "p");
  ASSERT_EQ(CoreAddAccount(session, a.get(), nullptr), kCoreOk);
  ASSERT_EQ(CoreAddAccount(session, b.get(), nullptr), kCoreOk);

  ASSERT_EQ(CoreReorderAccount(session, IdAt(0), 1), kCoreOk);
  EXPECT_EQ(CoreReorderAccount(session, IdAt(0), 7), kCoreNotFound);

  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, IdAt(0), &fetched), kCoreOk);
  EXPECT_STREQ(fetched.description, "b");
}

TEST_F(CoreInterfaceTest, LoadIndexAndReadEntries) {
  ASSERT_EQ(Open(), kCoreOk);

  const Draft alpha = MakeDraft("alpha", "p");
  const Draft beta = MakeDraft("beta", "p");
  ASSERT_EQ(CoreAddAccount(session, alpha.get(), nullptr), kCoreOk);
  ASSERT_EQ(CoreAddAccount(session, beta.get(), nullptr), kCoreOk);

  std::size_t count = 0;
  ASSERT_EQ(CoreLoadIndex(session, &count), kCoreOk);
  EXPECT_EQ(count, 2u);

  CoreAccountEntry entry{};
  ASSERT_EQ(CoreGetIndexEntry(session, 0, &entry), kCoreOk);
  EXPECT_EQ(entry.position, 0);
  EXPECT_STREQ(entry.description, "alpha");

  ASSERT_EQ(CoreGetIndexEntry(session, 1, &entry), kCoreOk);
  EXPECT_EQ(entry.position, 1);
  EXPECT_STREQ(entry.description, "beta");

  EXPECT_EQ(CoreGetIndexEntry(session, 2, &entry), kCoreNotFound);

  CoreClearIndex(session);
  EXPECT_EQ(CoreGetIndexEntry(session, 0, &entry), kCoreNotFound);
}

TEST_F(CoreInterfaceTest, ClearAccountDropsLoadedAccount) {
  ASSERT_EQ(Open(), kCoreOk);

  const Draft account = MakeDraft("d", "p");
  ASSERT_EQ(CoreAddAccount(session, account.get(), nullptr), kCoreOk);

  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, IdAt(0), &fetched), kCoreOk);

  CoreClearAccount(session);
}

TEST_F(CoreInterfaceTest, ChangeMasterPassword) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft account = MakeDraft("d", "s3cr3t");
  ASSERT_EQ(CoreAddAccount(session, account.get(), nullptr), kCoreOk);

  EXPECT_EQ(CoreChangeMasterPassword(session, "nope", 4, "new", 3, nullptr),
            kCoreWrongPassword);
  EXPECT_EQ(CoreChangeMasterPassword(session, kPassword, kPasswordSize, "new",
                                     0, nullptr),
            kCoreInvalidArgument);
  ASSERT_EQ(CoreChangeMasterPassword(session, kPassword, kPasswordSize, "new",
                                     3, &kTestKdf),
            kCoreOk);

  CoreClose(session);
  EXPECT_EQ(CoreUnlock(session, test_file.c_str(), kPassword, kPasswordSize),
            kCoreWrongPassword);
  ASSERT_EQ(CoreUnlock(session, test_file.c_str(), "new", 3), kCoreOk);
  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, IdAt(0), &fetched), kCoreOk);
  EXPECT_EQ(ReadField(session, 0).value, "s3cr3t");
}

TEST_F(CoreInterfaceTest, ChangeMasterPasswordRejectsNullArguments) {
  ASSERT_EQ(Open(), kCoreOk);
  EXPECT_EQ(CoreChangeMasterPassword(nullptr, "a", 1, "b", 1, nullptr),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreChangeMasterPassword(session, nullptr, 1, "b", 1, nullptr),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreChangeMasterPassword(session, "a", 1, nullptr, 1, nullptr),
            kCoreInvalidArgument);
}

TEST_F(CoreInterfaceTest, SearchCountAndCompact) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft bank = MakeDraft("My Bank", "p");
  const Draft mail = MakeDraft("Email", "p");
  const Draft old_bank = MakeDraft("bank (old)", "p");
  ASSERT_EQ(CoreAddAccount(session, bank.get(), nullptr), kCoreOk);
  ASSERT_EQ(CoreAddAccount(session, mail.get(), nullptr), kCoreOk);
  ASSERT_EQ(CoreAddAccount(session, old_bank.get(), nullptr), kCoreOk);

  std::size_t count = 0;
  ASSERT_EQ(CoreCount(session, &count), kCoreOk);
  EXPECT_EQ(count, 3u);
  ASSERT_EQ(CoreLoadIndex(session, &count), kCoreOk);

  std::array<std::size_t, 1> indices{};
  ASSERT_EQ(CoreSearchIndex(session, "BANK", 4, indices.data(), indices.size(),
                            &count),
            kCoreOk);
  EXPECT_EQ(count, 2u);  // Total matches, even though only one fits.
  EXPECT_EQ(indices[0], 0u);

  ASSERT_EQ(CoreSearchIndex(session, nullptr, 0, nullptr, 0, &count), kCoreOk);
  EXPECT_EQ(count, 3u);

  EXPECT_EQ(CoreSearchIndex(session, nullptr, 1, nullptr, 0, &count),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreSearchIndex(session, "a", 1, nullptr, 1, &count),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreSearchIndex(session, "a", 1, nullptr, 0, nullptr),
            kCoreInvalidArgument);

  EXPECT_EQ(CoreCompact(session), kCoreOk);
  EXPECT_EQ(CoreCompact(nullptr), kCoreInvalidArgument);
  EXPECT_EQ(CoreCount(session, nullptr), kCoreInvalidArgument);
}

TEST_F(CoreInterfaceTest, AddAccountReportsTheIdUsedByTheIndex) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft account = MakeDraft("d", "p");
  std::int64_t id = -1;
  ASSERT_EQ(CoreAddAccount(session, account.get(), &id), kCoreOk);

  std::size_t count = 0;
  ASSERT_EQ(CoreLoadIndex(session, &count), kCoreOk);
  CoreAccountEntry entry{};
  ASSERT_EQ(CoreGetIndexEntry(session, 0, &entry), kCoreOk);
  EXPECT_EQ(entry.id, id);
  EXPECT_EQ(entry.position, 0);

  CoreAccountHeader fetched{};
  ASSERT_EQ(CoreGetAccount(session, id, &fetched), kCoreOk);
  ASSERT_EQ(CoreRemoveAccount(session, id), kCoreOk);
  EXPECT_EQ(CoreGetAccount(session, id, &fetched), kCoreNotFound);
}

TEST_F(CoreInterfaceTest, EditWithStaleRevisionReportsConflict) {
  ASSERT_EQ(Open(), kCoreOk);
  const Draft original = MakeDraft("d", "p1");
  std::int64_t id = -1;
  ASSERT_EQ(CoreAddAccount(session, original.get(), &id), kCoreOk);

  CoreAccountHeader read{};
  ASSERT_EQ(CoreGetAccount(session, id, &read), kCoreOk);
  EXPECT_EQ(read.revision, 0);

  const Draft first = MakeDraft("d", "p2");
  ASSERT_EQ(CoreEditAccount(session, id, read.revision, first.get()), kCoreOk);
  const Draft second = MakeDraft("d", "p3");
  EXPECT_EQ(CoreEditAccount(session, id, read.revision, second.get()),
            kCoreConflict);

  ASSERT_EQ(CoreGetAccount(session, id, &read), kCoreOk);
  EXPECT_EQ(ReadField(session, 0).value, "p2");
  EXPECT_EQ(read.revision, 1);

  std::size_t count = 0;
  ASSERT_EQ(CoreLoadIndex(session, &count), kCoreOk);
  CoreAccountEntry entry{};
  ASSERT_EQ(CoreGetIndexEntry(session, 0, &entry), kCoreOk);
  EXPECT_EQ(entry.revision, 1);
}

TEST_F(CoreInterfaceTest, CheckExternalChanges) {
  ASSERT_EQ(Open(), kCoreOk);
  bool changed = true;
  ASSERT_EQ(CoreCheckExternalChanges(session, &changed), kCoreOk);
  EXPECT_FALSE(changed);

  CoreSession* other = CoreNew();
  ASSERT_NE(other, nullptr);
  ASSERT_EQ(CoreUnlock(other, test_file.c_str(), kPassword, kPasswordSize),
            kCoreOk);
  const Draft account = MakeDraft("d", "p");
  ASSERT_EQ(CoreAddAccount(other, account.get(), nullptr), kCoreOk);
  CoreFree(other);

  ASSERT_EQ(CoreCheckExternalChanges(session, &changed), kCoreOk);
  EXPECT_TRUE(changed);

  EXPECT_EQ(CoreCheckExternalChanges(session, nullptr), kCoreInvalidArgument);
  EXPECT_EQ(CoreCheckExternalChanges(nullptr, &changed), kCoreInvalidArgument);
}

TEST_F(CoreInterfaceTest, LockAndUnlockLocked) {
  ASSERT_EQ(Open(), kCoreOk);
  EXPECT_FALSE(CoreIsLocked(session));

  CoreLock(session);
  EXPECT_TRUE(CoreIsLocked(session));
  EXPECT_FALSE(CoreIsOpen(session));
  EXPECT_EQ(CoreUnlockLocked(session, "nope", 4), kCoreWrongPassword);
  EXPECT_TRUE(CoreIsLocked(session));
  ASSERT_EQ(CoreUnlockLocked(session, kPassword, kPasswordSize), kCoreOk);
  EXPECT_TRUE(CoreIsOpen(session));

  CoreClose(session);
  EXPECT_FALSE(CoreIsLocked(session));
  EXPECT_EQ(CoreUnlockLocked(session, kPassword, kPasswordSize), kCoreNotFound);
  EXPECT_EQ(CoreUnlockLocked(nullptr, kPassword, kPasswordSize),
            kCoreInvalidArgument);
  EXPECT_EQ(CoreUnlockLocked(session, nullptr, 0), kCoreInvalidArgument);
}

TEST_F(CoreInterfaceTest, ExportAndImportRoundTrip) {
  const std::string export_file = test_file + ".pmvault";
  const std::string other_file = test_file + ".other.sqlite3";
  std::remove(export_file.c_str());
  std::remove(other_file.c_str());

  ASSERT_EQ(Open(), kCoreOk);
  CoreAccountDraft* draft = CoreDraftNew();
  ASSERT_NE(draft, nullptr);
  ASSERT_EQ(CoreDraftSetDescription(draft, "site", 4), kCoreOk);
  ASSERT_EQ(CoreDraftAddField(draft, kCoreFieldText, "Password", 8, "pw", 2),
            kCoreOk);
  ASSERT_EQ(CoreAddAccount(session, draft, nullptr), kCoreOk);
  CoreDraftFree(draft);
  ASSERT_EQ(CoreExportVault(session, export_file.c_str()), kCoreOk);
  EXPECT_EQ(CoreExportVault(session, export_file.c_str()), kCoreAlreadyExists);

  ASSERT_EQ(CoreCreate(session, other_file.c_str(), "other", 5, &kTestKdf),
            kCoreOk);
  EXPECT_EQ(CoreImportVault(session, export_file.c_str(), "nope", 4, nullptr),
            kCoreWrongPassword);
  std::size_t imported = 0;
  ASSERT_EQ(CoreImportVault(session, export_file.c_str(), kPassword,
                            kPasswordSize, &imported),
            kCoreOk);
  EXPECT_EQ(imported, 1u);
  std::size_t count = 0;
  ASSERT_EQ(CoreCount(session, &count), kCoreOk);
  EXPECT_EQ(count, 1u);

  EXPECT_EQ(CoreExportVault(session, nullptr), kCoreInvalidArgument);
  EXPECT_EQ(CoreImportVault(session, export_file.c_str(), nullptr, 0, nullptr),
            kCoreInvalidArgument);

  CoreClose(session);
  std::remove(export_file.c_str());
  std::remove(other_file.c_str());
}
