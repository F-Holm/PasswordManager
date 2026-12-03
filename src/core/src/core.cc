#include "core/core.h"

#include <algorithm>
#include <array>
#include <cctype>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <functional>
#include <optional>
#include <span>
#include <string_view>
#include <utility>
#include <vector>

#include "types/account_fields.h"
#include "vault_export.h"

namespace {

// Domain-separates the two independently-encrypted fields of an account so
// their ciphertexts (and authentication tags) can never be swapped for one
// another. Each label is followed by the account's uid in the AAD (see
// AccountAad), which also stops fields being moved between accounts.
constexpr std::string_view kDescriptionAad = "account.description";
constexpr std::string_view kDataAad = "account.data";
constexpr std::string_view kVerifierAad = "vault.verifier";

std::span<const std::byte> AsBytes(std::string_view value) noexcept {
  return {reinterpret_cast<const std::byte*>(value.data()), value.size()};
}

CoreStatus FromDBStatus(DBStatus status) noexcept {
  switch (status) {
    case DBStatus::kOk:
      return CoreStatus::kOk;
    case DBStatus::kNotFound:
      return CoreStatus::kNotFound;
    case DBStatus::kBusy:
      return CoreStatus::kBusy;
    case DBStatus::kAlreadyExists:
      return CoreStatus::kAlreadyExists;
    case DBStatus::kConflict:
      return CoreStatus::kConflict;
    case DBStatus::kClosed:
      return CoreStatus::kLocked;
    case DBStatus::kError:
      break;
  }
  return CoreStatus::kError;
}

using Uid = std::array<std::byte, AccountSize::kUid>;

// Additional authenticated data for one field of the account `uid`:
// `label || uid`.
std::vector<std::byte> AccountAad(std::string_view label, const Uid& uid) {
  std::vector<std::byte> aad;
  aad.reserve(label.size() + uid.size());
  const std::span<const std::byte> label_bytes = AsBytes(label);
  aad.insert(aad.end(), label_bytes.begin(), label_bytes.end());
  aad.insert(aad.end(), uid.begin(), uid.end());
  return aad;
}

}  // namespace

std::string_view ToString(CoreStatus status) noexcept {
  switch (status) {
    case CoreStatus::kOk:
      return "ok";
    case CoreStatus::kNotFound:
      return "not found";
    case CoreStatus::kConflict:
      return "conflict";
    case CoreStatus::kBusy:
      return "busy";
    case CoreStatus::kLocked:
      return "locked";
    case CoreStatus::kWrongPassword:
      return "wrong password";
    case CoreStatus::kInvalidArgument:
      return "invalid argument";
    case CoreStatus::kAlreadyExists:
      return "already exists";
    case CoreStatus::kCorrupted:
      return "corrupted";
    case CoreStatus::kBufferTooSmall:
      return "buffer too small";
    case CoreStatus::kUnsupportedVersion:
      return "unsupported version";
    case CoreStatus::kError:
      break;
  }
  return "error";
}

void AccountPlain::SetZero() noexcept {
  revision = 0;
  Crypto::SecureClear(std::as_writable_bytes(std::span(description)));
  fields.Clear();
}

AccountPlain::~AccountPlain() noexcept {
  SetZero();
}

void AccountEntry::SetZero() noexcept {
  id = -1;
  position = -1;
  revision = 0;
  Crypto::SecureClear(std::as_writable_bytes(std::span(description)));
}

AccountEntry::~AccountEntry() noexcept {
  SetZero();
}

bool SetAccountField(std::span<char> field, std::string_view value) noexcept {
  if (value.size() > field.size()) {
    return false;
  }
  std::memset(field.data(), 0, field.size());
  std::memcpy(field.data(), value.data(), value.size());
  return true;
}

std::string_view GetAccountField(std::span<const char> field) noexcept {
  const auto* end =
      static_cast<const char*>(std::memchr(field.data(), '\0', field.size()));
  const std::size_t length = end != nullptr
                                 ? static_cast<std::size_t>(end - field.data())
                                 : field.size();
  return {field.data(), length};
}

Core::Core() noexcept = default;

Core::~Core() {
  Close();
}

// NOLINTNEXTLINE(bugprone-easily-swappable-parameters): named for callers.
CoreStatus Core::Create(std::string_view db_path,
                        std::string_view master_password,
                        const Crypto::KdfParams& kdf_params) {
  Close();
  if (master_password.empty() || !Crypto::IsValidKdfParams(kdf_params)) {
    return CoreStatus::kInvalidArgument;
  }

  VaultMeta meta;
  meta.kdf_params = kdf_params;
  if (!Crypto::RandomBytes(meta.kdf_salt)) {
    return CoreStatus::kError;
  }

  SecureBuffer key = NewKey();
  if (!DeriveKey(master_password, meta, View(key))) {
    return CoreStatus::kInvalidArgument;
  }
  if (!SealVerifier(View(key), meta)) {
    return CoreStatus::kError;
  }

  if (!db_.Open(db_path)) {
    return CoreStatus::kError;
  }

  // Refuse to adopt a file that already holds accounts: they were encrypted
  // with some other key.
  const auto count = db_.Count();
  CoreStatus status = CoreStatus::kOk;
  if (!count.has_value()) {
    status = FromDBStatus(count.error());
  } else if (*count > 0) {
    status = CoreStatus::kAlreadyExists;
  } else {
    status = FromDBStatus(db_.CreateMeta(meta));
  }

  if (status != CoreStatus::kOk) {
    db_.Close();
    return status;
  }

  AdoptKey(std::move(key));
  key_epoch_ = meta.key_epoch;
  db_path_ = db_path;
  SnapshotDataVersion();
  return CoreStatus::kOk;
}

// NOLINTNEXTLINE(bugprone-easily-swappable-parameters): named for callers.
CoreStatus Core::Unlock(std::string_view db_path,
                        std::string_view master_password) {
  Close();

  if (!db_.Open(db_path, DB::OpenMode::kExistingOnly)) {
    return std::filesystem::exists(std::filesystem::path(db_path))
               ? CoreStatus::kError
               : CoreStatus::kNotFound;
  }

  const auto meta = db_.GetMeta();
  if (!meta.has_value()) {
    db_.Close();
    return meta.error() == DBStatus::kError ? CoreStatus::kCorrupted
                                            : FromDBStatus(meta.error());
  }
  if (meta->version > VaultMeta::kCurrentVersion) {
    db_.Close();
    return CoreStatus::kUnsupportedVersion;
  }
  // Out-of-range KDF parameters can only come from a damaged or tampered
  // file; refuse them before running Argon2 with them.
  if (meta->version < VaultMeta::kMinSupportedVersion ||
      !Crypto::IsValidKdfParams(meta->kdf_params)) {
    db_.Close();
    return CoreStatus::kCorrupted;
  }

  SecureBuffer key = NewKey();
  if (!DeriveKey(master_password, *meta, View(key))) {
    db_.Close();
    return CoreStatus::kCorrupted;
  }
  if (!CheckVerifier(View(key), *meta)) {
    db_.Close();
    return CoreStatus::kWrongPassword;
  }
  if (meta->version < VaultMeta::kCurrentVersion) {
    VaultMeta migrated = *meta;
    const CoreStatus status = MigrateVault(migrated, View(key));
    if (status != CoreStatus::kOk) {
      db_.Close();
      return status;
    }
  }

  AdoptKey(std::move(key));
  key_epoch_ = meta->key_epoch;
  db_path_ = db_path;
  SnapshotDataVersion();
  return CoreStatus::kOk;
}

// NOLINTBEGIN(bugprone-easily-swappable-parameters): named for callers.
CoreStatus Core::ChangeMasterPassword(
    std::string_view current_password, std::string_view new_password,
    const std::optional<Crypto::KdfParams>& kdf_params) {
  // NOLINTEND(bugprone-easily-swappable-parameters)
  if (!IsOpen()) {
    return CoreStatus::kLocked;
  }
  if (new_password.empty() ||
      (kdf_params.has_value() && !Crypto::IsValidKdfParams(*kdf_params))) {
    return CoreStatus::kInvalidArgument;
  }

  // The body runs inside one write transaction, so no other program can add
  // or edit an account (under the old key) between reading every account
  // and committing the re-encrypted ones. `result` carries the precise
  // reason when the body aborts.
  CoreStatus result = CoreStatus::kOk;
  SecureBuffer old_key = NewKey();
  SecureBuffer new_key = NewKey();
  VaultMeta new_meta;

  const auto fail = [&result](CoreStatus status) {
    result = status;
    return DBStatus::kError;  // Any non-kOk value rolls back.
  };

  const DBStatus db_status = db_.RunInTransaction([&]() -> DBStatus {
    const auto meta = db_.GetMeta();
    if (!meta.has_value()) {
      return fail(FromDBStatus(meta.error()));
    }

    if (!DeriveKey(current_password, *meta, View(old_key)) ||
        !CheckVerifier(View(old_key), *meta)) {
      return fail(CoreStatus::kWrongPassword);
    }

    new_meta = *meta;
    new_meta.kdf_params = kdf_params.value_or(meta->kdf_params);
    new_meta.key_epoch = meta->key_epoch + 1;
    if (!Crypto::RandomBytes(new_meta.kdf_salt)) {
      return fail(CoreStatus::kError);
    }
    if (!DeriveKey(new_password, new_meta, View(new_key))) {
      return fail(CoreStatus::kInvalidArgument);
    }
    if (!SealVerifier(View(new_key), new_meta)) {
      return fail(CoreStatus::kError);
    }

    auto accounts = db_.GetAllAccounts();
    if (!accounts.has_value()) {
      return fail(FromDBStatus(accounts.error()));
    }
    // One guarded AccountPlain, reused (and overwritten) for every account.
    const auto plain = MakeSecureUnique<AccountPlain>();
    for (auto& [id, binary] : *accounts) {
      if (!Decode(View(old_key), binary, *plain)) {
        return fail(CoreStatus::kCorrupted);
      }
      // Encode resets `binary`, revision included, so read both first.
      const auto uid = binary.uid;
      const std::int64_t revision = binary.revision;
      if (!Encode(View(new_key), *plain, uid, binary)) {
        return fail(CoreStatus::kError);
      }
      const DBStatus update = db_.UpdateAccount(id, revision, binary);
      if (update != DBStatus::kOk) {
        return fail(FromDBStatus(update));
      }
    }

    const DBStatus update_meta = db_.UpdateMeta(new_meta);
    if (update_meta != DBStatus::kOk) {
      return fail(FromDBStatus(update_meta));
    }
    return DBStatus::kOk;
  });

  if (db_status != DBStatus::kOk) {
    return result != CoreStatus::kOk ? result : FromDBStatus(db_status);
  }

  AdoptKey(std::move(new_key));
  key_epoch_ = new_meta.key_epoch;
  ClearIndex();
  ClearAccount();
  return CoreStatus::kOk;
}

CoreStatus Core::MigrateVault(VaultMeta& meta, KeyView key) {
  // kMigrations[i] upgrades a vault from kMinSupportedVersion + i to the
  // next version. A format change adds a step here, bumps kCurrentVersion
  // and leaves kMinSupportedVersion alone, so older vaults keep opening.
  static constexpr std::array<MigrationStep,
                              VaultMeta::kCurrentVersion -
                                  VaultMeta::kMinSupportedVersion>
      kMigrations{};

  CoreStatus result = CoreStatus::kOk;
  const DBStatus db_status = db_.RunInTransaction([&]() -> DBStatus {
    for (std::int64_t version = meta.version;
         version < VaultMeta::kCurrentVersion; ++version) {
      const auto step =
          static_cast<std::size_t>(version - VaultMeta::kMinSupportedVersion);
      result = (this->*kMigrations.at(step))(key);
      if (result != CoreStatus::kOk) {
        return DBStatus::kError;  // Rolls back every step.
      }
    }
    VaultMeta upgraded = meta;
    upgraded.version = VaultMeta::kCurrentVersion;
    const DBStatus update = db_.UpdateMeta(upgraded);
    if (update != DBStatus::kOk) {
      result = FromDBStatus(update);
      return update;
    }
    return DBStatus::kOk;
  });
  if (db_status != DBStatus::kOk) {
    return result != CoreStatus::kOk ? result : FromDBStatus(db_status);
  }
  meta.version = VaultMeta::kCurrentVersion;
  return CoreStatus::kOk;
}

void Core::AdoptKey(SecureBuffer key) noexcept {
  master_key_ = std::move(key);
  // Where the OS cannot protect pages the key simply stays readable.
  (void)master_key_.SetAccess(Crypto::SecureAccess::kNone);
}

SecureBuffer Core::NewKey() {
  return SecureBuffer(Crypto::Size::kKey);
}

Core::KeyView Core::View(const SecureBuffer& key) noexcept {
  return key.Bytes().first<Crypto::Size::kKey>();
}

Core::MutableKeyView Core::View(SecureBuffer& key) noexcept {
  return key.Bytes().first<Crypto::Size::kKey>();
}

bool Core::DeriveKey(std::string_view password, const VaultMeta& meta,
                     MutableKeyView key) {
  return Crypto::Kdf(AsBytes(password), meta.kdf_salt, meta.kdf_params, key);
}

bool Core::SealVerifier(KeyView key, VaultMeta& meta) {
  // The verifier plaintext is a fixed all-zero block: AES-GCM's tag is what
  // proves the key right, and the zero check in CheckVerifier is a second,
  // independent guard.
  meta.verifier.fill(std::byte{0});
  if (!Crypto::RandomBytes(meta.verifier_iv)) {
    return false;
  }
  return Crypto::Encrypt(key.data(), meta.verifier_iv.data(),
                         AsBytes(kVerifierAad), meta.verifier,
                         meta.verifier_tag.data());
}

bool Core::CheckVerifier(KeyView key, const VaultMeta& meta) {
  std::array<std::byte, VaultMeta::kVerifierSize> block = meta.verifier;
  const bool ok =
      Crypto::Decrypt(key.data(), meta.verifier_iv.data(),
                      AsBytes(kVerifierAad), block, meta.verifier_tag.data());
  return ok && std::ranges::all_of(
                   block, [](std::byte b) { return b == std::byte{0}; });
}

void Core::Close() noexcept {
  Lock();
  db_path_.clear();
}

void Core::Lock() noexcept {
  db_.Close();
  master_key_.Reset();
  key_epoch_ = 0;
  data_version_ = 0;
  ClearIndex();
  ClearAccount();
}

bool Core::IsLocked() const noexcept {
  return !db_path_.empty() && !IsOpen();
}

CoreStatus Core::UnlockLocked(std::string_view master_password) {
  if (db_path_.empty()) {
    return CoreStatus::kNotFound;
  }
  // Unlock starts by closing, which forgets the path: keep a copy so a
  // failed attempt leaves the session locked on the same vault.
  std::string path = db_path_;
  const CoreStatus status = Unlock(path, master_password);
  if (status != CoreStatus::kOk) {
    db_path_ = std::move(path);
  }
  return status;
}

bool Core::IsOpen() const noexcept {
  return !master_key_.Empty() && db_.IsOpen();
}

bool Core::Encode(KeyView key, const AccountPlain& account,
                  const std::array<std::byte, AccountSize::kUid>& uid,
                  AccountBinary& out) {
  out.SetZero();
  out.uid = uid;

  // Padded, so the ciphertext size does not tell how many fields there are.
  account.fields.Serialize(out.data);

  // AES-GCM requires the (key, IV) pair to never repeat, so every encryption
  // draws brand new IVs from the OS CSPRNG rather than reusing or deriving
  // them.
  if (!Crypto::RandomBytes(out.iv_description) ||
      !Crypto::RandomBytes(out.iv_data)) {
    out.SetZero();
    return false;
  }

  // Encrypt the description in a guarded scratch buffer, so its plaintext
  // never lands in `out`, which lives in ordinary memory.
  SecureBuffer description(out.description.size());
  std::memcpy(description.Bytes().data(), account.description.data(),
              description.Size());
  const bool description_ok =
      Crypto::Encrypt(key.data(), out.iv_description.data(),
                      AccountAad(kDescriptionAad, out.uid), description.Bytes(),
                      out.tag_description.data());
  std::memcpy(out.description.data(), description.Bytes().data(),
              out.description.size());
  const bool data_ok = Crypto::Encrypt(key.data(), out.iv_data.data(),
                                       AccountAad(kDataAad, out.uid),
                                       out.data.Bytes(), out.tag_data.data());
  return description_ok && data_ok;
}

bool Core::Decode(KeyView key, AccountBinary& binary, AccountPlain& out) {
  // Reject sizes Encode never writes before spending a decryption on them.
  if (!IsValidPaddedSize(binary.data.Size())) {
    return false;
  }
  // Decrypt the description inside `out` (guarded memory) rather than in
  // `binary`, which lives in ordinary memory. The data is already guarded:
  // binary.data is a SecureBuffer.
  const std::span<std::byte> description =
      std::as_writable_bytes(std::span(out.description));
  std::memcpy(description.data(), binary.description.data(),
              description.size());
  const bool description_ok =
      Crypto::Decrypt(key.data(), binary.iv_description.data(),
                      AccountAad(kDescriptionAad, binary.uid), description,
                      binary.tag_description.data());
  const bool data_ok = Crypto::Decrypt(
      key.data(), binary.iv_data.data(), AccountAad(kDataAad, binary.uid),
      binary.data.Bytes(), binary.tag_data.data());
  if (!description_ok || !data_ok ||
      !AccountFields::Parse(binary.data.Bytes(), out.fields)) {
    out.SetZero();
    return false;
  }
  return true;
}

bool Core::DecodeDescription(const AccountIndex& index,
                             AccountEntry& out) const {
  // Decrypt inside `out` (guarded memory, see LoadIndex), never in `index`.
  const std::span<std::byte> description =
      std::as_writable_bytes(std::span(out.description));
  std::memcpy(description.data(), index.description.data(), description.size());
  const bool ok =
      Crypto::Decrypt(View(master_key_).data(), index.iv_description.data(),
                      AccountAad(kDescriptionAad, index.uid), description,
                      index.tag_description.data());
  if (!ok) {
    out.SetZero();
    return false;
  }

  out.id = index.id;
  out.position = index.position;
  out.revision = index.revision;
  return true;
}

CoreStatus Core::WriteWithCurrentKey(const std::function<CoreStatus()>& write) {
  if (!IsOpen()) {
    return CoreStatus::kLocked;
  }

  // The epoch check and the write share one transaction: a password change
  // committed by another program either happens before (and the write is
  // refused) or after (and re-encrypts what was written).
  CoreStatus result = CoreStatus::kOk;
  bool stale_key = false;
  const DBStatus db_status = db_.RunInTransaction([&]() -> DBStatus {
    const auto meta = db_.GetMeta();
    if (!meta.has_value()) {
      result = FromDBStatus(meta.error());
      return DBStatus::kError;
    }
    if (meta->key_epoch != key_epoch_) {
      stale_key = true;
      result = CoreStatus::kLocked;
      return DBStatus::kError;
    }
    result = write();
    return result == CoreStatus::kOk ? DBStatus::kOk : DBStatus::kError;
  });

  if (stale_key) {
    // Our key no longer opens the vault: forget it so nothing is ever
    // written with it, and make the caller unlock again (UnlockLocked).
    Lock();
  }
  if (db_status != DBStatus::kOk) {
    return result != CoreStatus::kOk ? result : FromDBStatus(db_status);
  }
  return CoreStatus::kOk;
}

bool Core::KeyIsStale() {
  const auto meta = db_.GetMeta();
  if (meta.has_value() && meta->key_epoch != key_epoch_) {
    Lock();
    return true;
  }
  return false;
}

CoreStatus Core::AddAccount(const AccountPlain& account, std::int64_t* out_id) {
  if (!IsOpen()) {
    return CoreStatus::kLocked;
  }

  std::array<std::byte, AccountSize::kUid> uid{};
  if (!Crypto::RandomBytes(uid)) {
    return CoreStatus::kError;
  }

  AccountBinary binary;
  {
    const KeyReader key(*this);
    if (!key.Ok() || !Encode(View(master_key_), account, uid, binary)) {
      return CoreStatus::kError;
    }
  }

  std::int64_t id = -1;
  const CoreStatus status = WriteWithCurrentKey(
      [&] { return FromDBStatus(db_.AddAccount(binary, &id)); });
  if (status == CoreStatus::kOk) {
    ClearIndex();
    if (out_id != nullptr) {
      *out_id = id;
    }
  }
  return status;
}

CoreStatus Core::EditAccount(std::int64_t id, std::int64_t expected_revision,
                             const AccountPlain& account) {
  const CoreStatus status = WriteWithCurrentKey([&] {
    // Keep the account's uid: it identifies the account, not its contents.
    const auto current = db_.GetAccount(id);
    if (!current.has_value()) {
      return FromDBStatus(current.error());
    }

    AccountBinary binary;
    const KeyReader key(*this);
    if (!key.Ok() ||
        !Encode(View(master_key_), account, current->uid, binary)) {
      return CoreStatus::kError;
    }
    return FromDBStatus(db_.UpdateAccount(id, expected_revision, binary));
  });
  if (status == CoreStatus::kOk) {
    ClearIndex();
    if (id == loaded_id_) {
      ClearAccount();
    }
  }
  return status;
}

CoreStatus Core::RemoveAccount(std::int64_t id) {
  const CoreStatus status =
      WriteWithCurrentKey([&] { return FromDBStatus(db_.DeleteAccount(id)); });
  if (status == CoreStatus::kOk) {
    ClearIndex();
    ClearAccount();
  }
  return status;
}

CoreStatus Core::ReorderAccount(std::int64_t id, std::int64_t to_position) {
  const CoreStatus status = WriteWithCurrentKey(
      [&] { return FromDBStatus(db_.MoveAccount(id, to_position)); });
  if (status == CoreStatus::kOk) {
    ClearIndex();
    ClearAccount();
  }
  return status;
}

CoreStatus Core::LoadIndex() {
  index_.clear();
  if (!IsOpen()) {
    return CoreStatus::kLocked;
  }

  // Snapshot before reading, so a change committed while reading is
  // reported by the next CheckExternalChanges().
  SnapshotDataVersion();
  auto raw = db_.GetAllIndex();
  if (!raw.has_value()) {
    return FromDBStatus(raw.error());
  }
  index_.reserve(raw->size());
  bool undecryptable = false;
  {
    const KeyReader key(*this);
    if (!key.Ok()) {
      return CoreStatus::kError;
    }
    for (const AccountIndex& entry : *raw) {
      // Decrypt straight into the guarded index, never into a temporary.
      if (!DecodeDescription(entry, index_.emplace_back())) {
        index_.pop_back();
        undecryptable = true;
      }
    }
  }
  // Entries that fail authentication are usually corrupted, but they all
  // fail if another program changed the master password.
  if (undecryptable && KeyIsStale()) {
    return CoreStatus::kLocked;
  }
  return CoreStatus::kOk;
}

const AccountEntryList& Core::Index() const noexcept {
  return index_;
}

void Core::ClearIndex() noexcept {
  index_.clear();
}

std::vector<std::size_t> Core::SearchIndex(std::string_view query) const {
  const auto lower = [](char c) {
    return static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
  };
  std::vector<std::size_t> matches;
  for (std::size_t i = 0; i < index_.size(); ++i) {
    const std::string_view description = GetAccountField(index_[i].description);
    const auto found = std::ranges::search(
        description, query,
        [&](char a, char b) { return lower(a) == lower(b); });
    if (query.empty() || !found.empty()) {
      matches.push_back(i);
    }
  }
  return matches;
}

void Core::SnapshotDataVersion() {
  data_version_ = db_.DataVersion().value_or(data_version_);
}

std::expected<bool, CoreStatus> Core::CheckExternalChanges() {
  if (!IsOpen()) {
    return std::unexpected(CoreStatus::kLocked);
  }
  const auto version = db_.DataVersion();
  if (!version.has_value()) {
    return std::unexpected(FromDBStatus(version.error()));
  }
  if (*version == data_version_) {
    return false;
  }
  data_version_ = *version;
  ClearIndex();
  ClearAccount();
  return true;
}

std::expected<std::size_t, CoreStatus> Core::Count() {
  if (!IsOpen()) {
    return std::unexpected(CoreStatus::kLocked);
  }
  const auto count = db_.Count();
  if (!count.has_value()) {
    return std::unexpected(FromDBStatus(count.error()));
  }
  return *count;
}

CoreStatus Core::Compact() {
  if (!IsOpen()) {
    return CoreStatus::kLocked;
  }
  return FromDBStatus(db_.Compact());
}

CoreStatus Core::ExportVault(std::string_view path) {
  if (!IsOpen()) {
    return CoreStatus::kLocked;
  }
  const std::filesystem::path target(path);
  std::error_code error;
  if (std::filesystem::exists(target, error)) {
    return CoreStatus::kAlreadyExists;
  }

  // Read the metadata and every account in one transaction, so the salt
  // and parameters written to the file are the ones of the key the
  // accounts are encrypted under.
  VaultMeta meta;
  std::vector<std::pair<std::int64_t, AccountBinary>> accounts;
  CoreStatus result = CoreStatus::kOk;
  bool stale_key = false;
  const DBStatus db_status = db_.RunInTransaction([&]() -> DBStatus {
    auto stored_meta = db_.GetMeta();
    if (!stored_meta.has_value()) {
      result = FromDBStatus(stored_meta.error());
      return DBStatus::kError;
    }
    if (stored_meta->key_epoch != key_epoch_) {
      stale_key = true;
      result = CoreStatus::kLocked;
      return DBStatus::kError;
    }
    auto stored_accounts = db_.GetAllAccounts();
    if (!stored_accounts.has_value()) {
      result = FromDBStatus(stored_accounts.error());
      return DBStatus::kError;
    }
    meta = *stored_meta;
    accounts = std::move(*stored_accounts);
    return DBStatus::kOk;
  });
  if (stale_key) {
    Lock();
  }
  if (db_status != DBStatus::kOk) {
    return result != CoreStatus::kOk ? result : FromDBStatus(db_status);
  }

  // The serialized fields of an account are exactly as long as its stored
  // (encrypted) data, so the payload size is known before decrypting.
  std::size_t payload_size = 4;
  for (const auto& [id, binary] : accounts) {
    payload_size += VaultExport::kEntryOverhead + binary.data.Size();
  }
  if (accounts.size() > UINT32_MAX ||
      payload_size > VaultExport::kMaxFileSize - VaultExport::kHeaderSize) {
    return CoreStatus::kError;
  }

  SecureBuffer file(VaultExport::kHeaderSize + payload_size);
  const std::span<std::byte> payload =
      file.Bytes().subspan(VaultExport::kHeaderSize);
  std::size_t offset = 0;
  VaultExport::PutU32(payload, offset,
                      static_cast<std::uint32_t>(accounts.size()));
  {
    const KeyReader key(*this);
    if (!key.Ok()) {
      return CoreStatus::kError;
    }
    const auto plain = MakeSecureUnique<AccountPlain>();
    for (auto& [id, binary] : accounts) {
      const std::size_t data_size = binary.data.Size();
      if (!Decode(View(master_key_), binary, *plain)) {
        return CoreStatus::kCorrupted;
      }
      SecureBuffer fields;
      plain->fields.Serialize(fields);
      if (fields.Size() != data_size) {
        return CoreStatus::kCorrupted;
      }
      std::memcpy(payload.data() + offset, plain->description.data(),
                  plain->description.size());
      offset += plain->description.size();
      VaultExport::PutU32(payload, offset,
                          static_cast<std::uint32_t>(fields.Size()));
      std::memcpy(payload.data() + offset, fields.Bytes().data(),
                  fields.Size());
      offset += fields.Size();
    }

    VaultExport::Header header;
    header.salt = meta.kdf_salt;
    header.kdf_params = meta.kdf_params;
    if (!Crypto::RandomBytes(header.iv)) {
      return CoreStatus::kError;
    }
    const auto header_bytes = file.Bytes().first<VaultExport::kHeaderSize>();
    VaultExport::WriteHeader(header, header_bytes);
    // The tag is not part of the AAD, so it can be filled in afterwards.
    if (!Crypto::Encrypt(View(master_key_).data(), header.iv.data(),
                         VaultExport::Aad(header_bytes), payload,
                         header.tag.data())) {
      return CoreStatus::kError;
    }
    VaultExport::WriteHeader(header, header_bytes);
  }

  // Everything in `file` is now ciphertext or public header data.
  std::filesystem::path temporary = target;
  temporary += ".tmp";
  {
    std::ofstream out(temporary, std::ios::binary | std::ios::trunc);
    out.write(reinterpret_cast<const char*>(file.Bytes().data()),
              static_cast<std::streamsize>(file.Size()));
    out.close();
    if (!out) {
      std::filesystem::remove(temporary, error);
      return CoreStatus::kError;
    }
  }
  std::filesystem::rename(temporary, target, error);
  if (error) {
    std::filesystem::remove(temporary, error);
    return CoreStatus::kError;
  }
  return CoreStatus::kOk;
}

// NOLINTNEXTLINE(bugprone-easily-swappable-parameters): named for callers.
CoreStatus Core::ImportVault(std::string_view path, std::string_view password,
                             std::size_t* out_count) {
  if (!IsOpen()) {
    return CoreStatus::kLocked;
  }
  const std::filesystem::path source(path);
  std::error_code error;
  const std::uintmax_t file_size = std::filesystem::file_size(source, error);
  if (error) {
    return std::filesystem::exists(source, error) ? CoreStatus::kError
                                                  : CoreStatus::kNotFound;
  }
  if (file_size < VaultExport::kHeaderSize ||
      file_size > VaultExport::kMaxFileSize) {
    return CoreStatus::kCorrupted;
  }

  SecureBuffer file(static_cast<std::size_t>(file_size));
  {
    std::ifstream in(source, std::ios::binary);
    in.read(reinterpret_cast<char*>(file.Bytes().data()),
            static_cast<std::streamsize>(file.Size()));
    if (!in || in.gcount() != static_cast<std::streamsize>(file.Size())) {
      return CoreStatus::kError;
    }
  }

  const auto header = VaultExport::ReadHeader(file.Bytes());
  if (!header.has_value()) {
    return header.error();
  }
  VaultMeta exported_meta;
  exported_meta.kdf_salt = header->salt;
  exported_meta.kdf_params = header->kdf_params;
  SecureBuffer exported_key = NewKey();
  if (!DeriveKey(password, exported_meta, View(exported_key))) {
    return CoreStatus::kCorrupted;
  }
  const std::span<std::byte> payload =
      file.Bytes().subspan(VaultExport::kHeaderSize);
  if (!Crypto::Decrypt(
          View(exported_key).data(), header->iv.data(),
          VaultExport::Aad(file.Bytes().first<VaultExport::kHeaderSize>()),
          payload, header->tag.data())) {
    return CoreStatus::kWrongPassword;
  }
  exported_key.Reset();

  std::size_t offset = 0;
  const std::optional<std::uint32_t> count =
      VaultExport::GetU32(payload, offset);
  if (!count.has_value()) {
    return CoreStatus::kCorrupted;
  }

  // Parse and add every account inside one transaction: a malformed entry
  // anywhere rolls back the ones added before it.
  const auto plain = MakeSecureUnique<AccountPlain>();
  const CoreStatus status = WriteWithCurrentKey([&]() -> CoreStatus {
    const KeyReader key(*this);
    if (!key.Ok()) {
      return CoreStatus::kError;
    }
    for (std::uint32_t i = 0; i < *count; ++i) {
      if (payload.size() - offset < VaultExport::kEntryOverhead) {
        return CoreStatus::kCorrupted;
      }
      std::memcpy(plain->description.data(), payload.data() + offset,
                  plain->description.size());
      offset += plain->description.size();
      const std::optional<std::uint32_t> size =
          VaultExport::GetU32(payload, offset);
      if (!size.has_value() || *size > payload.size() - offset ||
          !AccountFields::Parse(payload.subspan(offset, *size),
                                plain->fields)) {
        return CoreStatus::kCorrupted;
      }
      offset += *size;

      Uid uid{};
      if (!Crypto::RandomBytes(uid)) {
        return CoreStatus::kError;
      }
      AccountBinary binary;
      if (!Encode(View(master_key_), *plain, uid, binary)) {
        return CoreStatus::kError;
      }
      const DBStatus added = db_.AddAccount(binary);
      if (added != DBStatus::kOk) {
        return FromDBStatus(added);
      }
    }
    // Nothing may follow the last account.
    return offset == payload.size() ? CoreStatus::kOk : CoreStatus::kCorrupted;
  });
  if (status != CoreStatus::kOk) {
    return status;
  }
  ClearIndex();
  if (out_count != nullptr) {
    *out_count = *count;
  }
  return CoreStatus::kOk;
}

std::expected<const AccountPlain*, CoreStatus> Core::GetAccount(
    std::int64_t id) {
  ClearAccount();
  if (!IsOpen()) {
    return std::unexpected(CoreStatus::kLocked);
  }

  auto binary = db_.GetAccount(id);
  if (!binary.has_value()) {
    return std::unexpected(FromDBStatus(binary.error()));
  }

  loaded_account_ = MakeSecureUnique<AccountPlain>();
  bool decoded = false;
  {
    const KeyReader key(*this);
    if (!key.Ok()) {
      ClearAccount();
      return std::unexpected(CoreStatus::kError);
    }
    decoded = Decode(View(master_key_), *binary, *loaded_account_);
  }
  if (!decoded) {
    ClearAccount();
    return std::unexpected(KeyIsStale() ? CoreStatus::kLocked
                                        : CoreStatus::kCorrupted);
  }

  loaded_account_->revision = binary->revision;
  loaded_id_ = id;
  return loaded_account_.get();
}

const AccountPlain* Core::CurrentAccount() const noexcept {
  return loaded_account_.get();
}

void Core::ClearAccount() noexcept {
  loaded_account_.reset();
  loaded_id_ = -1;
}
