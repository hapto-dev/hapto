#include "HaptoPluginProcessor.h"

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstring>
#include <limits>
#include <memory>
#include <utility>

namespace hapto
{

namespace
{

// What a MidiBuffer stores beside each message's bytes: its frame and size.
constexpr std::size_t eventHeader = sizeof (juce::int32) + sizeof (juce::uint16);
// The room for one block's MIDI packets each way, and the longest SysEx the
// plugin may send whole, F0 and F7 included. In, it is four times what the
// plugin takes, so the plugin, not this adapter, judges a long SysEx and drops
// it whole while the messages after it still arrive. Out, one message the
// plugin downgrades to MIDI 1.0 can take four packets. A MidiBuffer walks its
// messages by a 16-bit size that counts the header too, so a longer SysEx,
// which addEvent still takes, would break the walk.
constexpr std::size_t midiRoom = 4 * static_cast<std::size_t> (HAPTO_MAX_EVENTS);
constexpr std::size_t sysexRoom = 65535 - eventHeader;
// The room for the plugin's MIDI out and for MIDI-CI's replies, which the
// plugin writes only as Audio Units, where the adapter sets HAPTO_MIDI_CI.
constexpr std::size_t midiOutRoom = midiRoom + static_cast<std::size_t> (HAPTO_MIDI_CI_EVENTS);
// The most bytes one block's MIDI out takes in a MidiBuffer: each packet a
// message of its own, at most six bytes and a SysEx's F0 and F7, and one
// SysEx the block ends that began in an earlier block.
constexpr std::size_t midiOutBytes = midiOutRoom * (eventHeader + 8) + eventHeader + sysexRoom;

// How many bytes a MIDI 1.0 message of `status` takes, as the Rust side's
// Bytes::length_of says: 0 for a SysEx's, an undefined one and a data byte.
constexpr int messageLength (std::uint32_t status) noexcept
{
    if ((status >= 0x80 && status <= 0xBF) || (status >= 0xE0 && status <= 0xEF) || status == 0xF2)
        return 3;
    if ((status >= 0xC0 && status <= 0xDF) || status == 0xF1 || status == 0xF3)
        return 2;
    if (status == 0xF6 || status == 0xF8 || (status >= 0xFA && status <= 0xFC) || status >= 0xFE)
        return 1;
    return 0;
}

// One whole MIDI 1.0 message, as a MidiBuffer holds it, as Universal MIDI
// Packets on the first group, written to `packets` from `count` whole or not
// at all: a channel message as message type 2, a system message as 1, a SysEx
// as 7-bit SysEx packets of six bytes each. It only copies. The plugin judges
// whether a SysEx is too long. Returns false for a message that has no room,
// which the caller counts as lost. As the Rust side's ByteStream does, it
// drops a message of an undefined status, a stray end of SysEx, and one
// shorter than its status says.
bool addPackets (std::vector<HaptoPacket>& packets, std::uint32_t& count, const juce::uint8* bytes,
                 int size, std::uint32_t frame) noexcept
{
    const auto left = packets.size() - count;
    const auto push = [&] (std::uint32_t first, std::uint32_t second) {
        packets[count++] = HaptoPacket { frame, { first, second, 0, 0 } };
    };
    if (size <= 0)
        return true;
    const auto status = static_cast<std::uint32_t> (bytes[0]);
    if (status == 0xF0)
    {
        const auto* data = bytes + 1;
        auto length = size - 1;
        if (length > 0 && data[length - 1] == 0xF7)
            --length;
        const auto parts = juce::jmax (1, (length + 5) / 6);
        if (static_cast<std::size_t> (parts) > left)
            return false;
        for (int part = 0; part < parts; ++part)
        {
            const auto chunk = juce::jlimit (0, 6, length - part * 6);
            const std::uint32_t form = parts == 1 ? 0 : part == 0 ? 1 : part == parts - 1 ? 3 : 2;
            std::array<std::uint32_t, 6> b {};
            for (int index = 0; index < chunk; ++index)
                b[static_cast<std::size_t> (index)] = data[part * 6 + index] & 0x7Fu;
            push (0x30000000u | form << 20 | static_cast<std::uint32_t> (chunk) << 16 | b[0] << 8 | b[1],
                  b[2] << 24 | b[3] << 16 | b[4] << 8 | b[5]);
        }
        return true;
    }
    const auto length = messageLength (status);
    if (length == 0 || size < length)
        return true;
    if (left == 0)
        return false;
    const std::uint32_t kind = status >= 0xF0 ? 0x1 : 0x2;
    const std::uint32_t first = length > 1 ? bytes[1] & 0x7Fu : 0;
    const std::uint32_t second = length > 2 ? bytes[2] & 0x7Fu : 0;
    push (kind << 28 | status << 16 | first << 8 | second, 0);
    return true;
}

// The plugin's table, checked against the header this adapter was built with.
const HaptoPlugin& table() noexcept
{
    return *hapto_plugin();
}

bool isCurrent (const HaptoPlugin& plugin) noexcept
{
    return plugin.abi_version == HAPTO_ABI_VERSION;
}

juce::String textOf (HaptoStr text)
{
    return juce::String::fromUTF8 (text.data, static_cast<int> (text.length));
}

// save's writer: the block replaces what the MemoryBlock held. Called from
// Rust, so it may not throw; an allocation failure ends the process instead.
void writeBlock (void* context, const std::uint8_t* data, std::size_t length) noexcept
{
    static_cast<juce::MemoryBlock*> (context)->replaceAll (data, length);
}

} // namespace

//==============================================================================
// A Hapto parameter, as JUCE sees it: named by its key, with every value read
// from and written to the plugin's store, so there is no second copy to keep
// in step.
class PluginProcessor::Parameter final : public juce::HostedAudioProcessorParameter
{
public:
    Parameter (const HaptoPlugin& plugin, HaptoInstance* instance, std::uint32_t index, const HaptoParamInfo& info,
               bool hostSendsShownValuesBack)
        : juce::HostedAudioProcessorParameter (1),
          plugin_ (plugin),
          instance_ (instance),
          index_ (index),
          key_ (textOf (info.key)),
          name_ (textOf (info.name)),
          unit_ (textOf (info.unit)),
          kind_ (info.kind),
          steps_ (static_cast<int> (info.steps)),
          default_ (static_cast<float> (info.default_normalized)),
          hostSendsShownValuesBack_ (hostSendsShownValuesBack)
    {
        told_.store (getValue());
    }

    // Any thread.
    float getValue() const override { return static_cast<float> (plugin_.get (instance_, index_)); }

    // Any thread, the audio thread included: a host write, which the
    // plugin snaps and stores. The host knows the stored value from then on.
    //
    // A write of the value that the host was last told, after the plugin
    // moved the parameter since, is the host's echo of a stale value: JUCE's
    // VST3 wrapper writes its own copy back through here. It is ignored, so
    // the newer value stands, and the next sync tells the host of it.
    //
    // A VST3 host also writes each value that it was shown back, on the
    // message thread and a few blocks later, when the parameter may have moved
    // on. The plugin remembers which those are, and they are ignored too. The
    // host's automation comes on the audio thread, so that check never leaves
    // it out. On Linux, JUCE's message thread may not be the thread that the
    // host writes back on, and those writes still land.
    void setValue (float newValue) override
    {
        if (hostSendsShownValuesBack_ && juce::MessageManager::existsAndIsCurrentThread()
            && plugin_.take_echo (instance_, index_, newValue))
            return;
        const auto told = told_.load();
        if (newValue == told && getValue() != told)
            return;
        plugin_.set (instance_, index_, newValue);
        told_.store (getValue());
    }

    float getDefaultValue() const override { return default_; }
    juce::String getName (int maximumStringLength) const override { return name_.substring (0, maximumStringLength); }
    juce::String getLabel() const override { return unit_; }
    juce::String getParameterID() const override { return key_; }

    // A bool or choice is stepped for the host; a stepped range stays
    // continuous.
    int getNumSteps() const override { return steps_ > 0 ? steps_ : AudioProcessor::getDefaultNumParameterSteps(); }
    bool isDiscrete() const override { return steps_ > 0; }
    bool isBoolean() const override { return kind_ == HAPTO_KIND_BOOL; }

    // Message thread, or any but audio.
    juce::String getText (float normalized, int maximumStringLength) const override
    {
        std::array<char, 256> text {};
        plugin_.text (instance_, index_, normalized, text.data(), text.size());
        return juce::String::fromUTF8 (text.data()).substring (0, maximumStringLength);
    }

    // JUCE has no way to say text means nothing: a failed parse answers the
    // current value, so the host's write changes nothing.
    float getValueForText (const juce::String& text) const override
    {
        // Counted to the NUL: getNumBytesAsUTF8() counts re-encoded characters,
        // which can run past the buffer of a string holding invalid UTF-8.
        const auto* utf8 = text.toRawUTF8();
        double normalized = 0.0;
        if (plugin_.parse (instance_, index_, HaptoStr { utf8, std::strlen (utf8) }, &normalized))
            return static_cast<float> (normalized);
        return getValue();
    }

    // Tells JUCE, and through it the host, of a value the plugin already
    // stored. On the message thread for an edit, and on the audio thread for a
    // value that a VST3 host should show and not record.
    void tell (float normalized)
    {
        told_.store (normalized);
        sendValueChangedMessageToListeners (normalized);
    }

    // Message thread, after a sync: tells the host the stored value if it
    // is not the last one the host was told or wrote.
    void tellIfMoved()
    {
        const auto value = getValue();
        if (value != told_.load())
            tell (value);
    }

    // Any thread but audio, after a load: the host re-reads every value
    // itself (JUCE's controller does on setComponentState).
    void forgetTold() { told_.store (getValue()); }

private:
    const HaptoPlugin& plugin_;
    HaptoInstance* const instance_;
    const std::uint32_t index_;
    const juce::String key_, name_, unit_;
    const std::uint32_t kind_;
    const int steps_;
    const float default_;
    const bool hostSendsShownValuesBack_;
    // What the host was last told or wrote, so a sync tells it only the
    // values that moved. Written on the audio thread too, by setValue.
    std::atomic<float> told_ { 0.0f };
};

//==============================================================================
PluginProcessor::BusesProperties PluginProcessor::busesOf (const HaptoPlugin& plugin)
{
    HaptoLayout layout { 0, 2 };
    if (isCurrent (plugin))
        plugin.layout (0, &layout);

    BusesProperties buses;
    if (layout.inputs > 0)
        buses = buses.withInput ("Input", juce::AudioChannelSet::canonicalChannelSet (static_cast<int> (layout.inputs)), true);
    return buses.withOutput ("Output", juce::AudioChannelSet::canonicalChannelSet (static_cast<int> (layout.outputs)), true);
}

PluginProcessor::PluginProcessor()
    : juce::AudioProcessor (busesOf (table())),
      plugin_ (table())
{
    // A plugin built against another hapto.h would be misread: refuse it.
    jassert (isCurrent (plugin_));
    if (! isCurrent (plugin_))
        return;

    // As Audio Units the plugin replies to MIDI-CI itself (processBlock),
    // but no Audio Units host has been shown to send its MIDI to the port
    // that asked, so a MIDI Message Report's notes and controllers could
    // play into a track. It reports nothing there until one is, which the
    // instance must know before its first reply.
    //
    // An Audio Units host may call prepareToPlay and releaseResources off the
    // message thread, as macOS does when it hosts the plugin in a process of
    // its own. A plugin that cannot move then activates and deactivates on
    // the main thread while that call waits.
    // Each field by name, so a field the header moves cannot take another's
    // value.
    HaptoHost host {};
    host.context = this;
    host.begin_edit = &onBeginEdit;
    host.perform_edit = &onPerformEdit;
    host.end_edit = &onEndEdit;
    host.restart = &onRestart;
    // Through JUCE's VST3 wrapper, processBlock takes these values instead,
    // because the wrapper makes an edit of any notification that comes on the
    // message thread, and Cubase records it.
    const bool showsInBlocks = wrapperType == wrapperType_VST3;
    if (! showsInBlocks)
        host.show_value = &onShowValue;
    if (wrapperType == wrapperType_AudioUnit || wrapperType == wrapperType_AudioUnitv3)
        host.flags |= HAPTO_HOST_NO_MIDI_REPORT | HAPTO_HOST_WAITS_FOR_MAIN;
    instance_ = plugin_.create (&host);
    if (instance_ == nullptr)
        return;

    const auto count = plugin_.param_count (instance_);
    parameters_.reserve (count);
    if (showsInBlocks)
        shown_.assign (count, HaptoShown {});
    for (std::uint32_t index = 0; index < count; ++index)
    {
        // parameters_ is indexed as the plugin's list is, so a gap would
        // misname every later one: stop at the first that cannot be read.
        HaptoParamInfo info {};
        if (! plugin_.param_info (instance_, index, &info))
            break;
        auto parameter = std::make_unique<Parameter> (plugin_, instance_, index, info, showsInBlocks);
        parameters_.push_back (parameter.get());
        if ((info.flags & HAPTO_PARAM_BYPASS) != 0)
            bypass_ = parameter.get();
        addParameter (parameter.release());
    }

    startTimerHz (60);
}

PluginProcessor::~PluginProcessor()
{
    // The tick first: no idle may run once the instance is gone. stopTimer
    // does not wait for a tick running on another thread, so, as for any
    // JUCE plugin, the processor must be destroyed on the message thread.
    stopTimer();
    if (instance_ != nullptr)
        plugin_.destroy (instance_);
}

void PluginProcessor::prepareToPlay (double sampleRate, int maximumExpectedSamplesPerBlock)
{
    if (instance_ == nullptr)
        return;

    const HaptoLayout layout { static_cast<std::uint32_t> (getMainBusNumInputChannels()),
                              static_cast<std::uint32_t> (getMainBusNumOutputChannels()) };
    const auto frames = static_cast<std::uint32_t> (juce::jmax (1, maximumExpectedSamplesPerBlock));
    // Refused where hapto.h's HaptoPlugin says, or for a layout the plugin does
    // not run with. A plugin that cannot move refuses it when JUCE's AAX
    // wrapper prepares again on the render thread for a longer block. After a
    // refusal, the processor already built plays on, unless the plugin panicked
    // as it built the next one, and so does the bypassed path. Its delay line is
    // left alone: blocks may be running.
    const auto activated = plugin_.activate (instance_, sampleRate, frames, layout);
    jassert (activated);
    if (! activated)
        return;
    // The activation's latency, which the host reads when this returns. No
    // block runs meanwhile, so the bypassed path's delay line may be resized.
    reportLatency();
    bypassDelay_.setSize (juce::jmax (1, getTotalNumInputChannels(), getTotalNumOutputChannels()),
                          juce::jmax (1, getLatencySamples()));
    bypassDelay_.clear();
    bypassPosition_ = 0;
    midiIn_.assign (midiRoom, HaptoPacket {});
    midiOut_.assign (midiOutRoom, HaptoPacket {});
    ranked_.assign (midiRoom, Ranked {});
    sysexOut_.clear();
    sysexOut_.reserve (sysexRoom);
    sysexGroup_ = -1;
    sysexOverflow_ = false;
    sysexSkipping_ = 0;
    for (std::size_t room = 0; room < outRooms_.size(); ++room)
    {
        outRooms_[room].clear();
        outRooms_[room].ensureSize (midiOutBytes);
        outRoomStorage_[room] = outRooms_[room].data.begin();
    }
}

void PluginProcessor::releaseResources()
{
    if (instance_ != nullptr)
        plugin_.deactivate (instance_);
}

void PluginProcessor::reset()
{
    if (instance_ != nullptr)
        plugin_.reset (instance_);
}

bool PluginProcessor::isBusesLayoutSupported (const BusesLayout& layouts) const
{
    if (! isCurrent (plugin_))
        return false;

    const auto inputs = static_cast<std::uint32_t> (layouts.getMainInputChannels());
    const auto outputs = static_cast<std::uint32_t> (layouts.getMainOutputChannels());
    const auto count = plugin_.layout_count();
    for (std::uint32_t index = 0; index < count; ++index)
    {
        HaptoLayout layout {};
        if (plugin_.layout (index, &layout) && layout.inputs == inputs && layout.outputs == outputs)
            return true;
    }
    return false;
}

void PluginProcessor::processBlock (juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midi)
{
    // The buffer carries the block's MIDI in and takes its MIDI out: what came
    // in goes to the plugin as packets, and only what the plugin sends goes
    // back out. Clearing keeps the buffer's storage.
    std::uint32_t received = 0;
    std::uint32_t lost = 0;
    for (const auto message : midi)
        if (! addPackets (midiIn_, received, message.data, message.numBytes,
                          static_cast<std::uint32_t> (juce::jmax (0, message.samplePosition))))
            ++lost;
    if (wrapperType == wrapperType_VST3)
        rankControllers (received);
    midi.clear();
    // A host's buffer that holds no room for MIDI out takes one held here,
    // so writing the plugin's MIDI into it allocates nothing.
    if (! isOutRoom (midi))
        for (auto& room : outRooms_)
            if (isOutRoom (room))
            {
                midi.swapWith (room);
                break;
            }
    bypassing_ = false;
    if (instance_ == nullptr)
    {
        buffer.clear();
        return;
    }

    // In place: JUCE's buffer holds the input in its first channels and
    // takes the output in the same ones.
    const auto channels = buffer.getNumChannels();
    std::uint32_t sent = 0;
    // Each field by name, so a field the header moves cannot take another's
    // value: six of them are uint32_t.
    HaptoProcess block {};
    block.inputs = buffer.getArrayOfReadPointers();
    block.outputs = buffer.getArrayOfWritePointers();
    block.input_count = static_cast<std::uint32_t> (juce::jmin (getMainBusNumInputChannels(), channels));
    block.output_count = static_cast<std::uint32_t> (juce::jmin (getMainBusNumOutputChannels(), channels));
    block.frames = static_cast<std::uint32_t> (buffer.getNumSamples());
    block.midi_in_count = received;
    block.midi_in = midiIn_.data();
    block.midi_out = midiOut_.data();
    block.midi_out_count = &sent;
    block.midi_out_capacity = static_cast<std::uint32_t> (midiOut_.size());
    // A MidiBuffer holds MIDI 1.0 alone. As Audio Units, the plugin replies
    // to MIDI-CI itself. A VST3 host handles MIDI-CI for its plugins, and
    // JUCE's standalone app sends the plugin's MIDI to an output that no
    // input pairs with, so neither sets the flag.
    block.flags = HAPTO_MIDI_OUT_1;
    if (wrapperType == wrapperType_AudioUnit || wrapperType == wrapperType_AudioUnitv3)
        block.flags |= HAPTO_MIDI_CI;
    block.midi_in_dropped = lost;
    std::uint32_t shown = 0;
    if (wrapperType == wrapperType_VST3)
    {
        block.shown = shown_.data();
        block.shown_count = &shown;
        block.shown_capacity = static_cast<std::uint32_t> (shown_.size());
    }
    plugin_.process (instance_, &block);
    // A notification on the audio thread takes the lock on JUCE's listeners,
    // as one for the host's automation does.
    for (std::uint32_t index = 0; index < shown && index < shown_.size(); ++index)
        if (auto* parameter = parameterAt (shown_[index].index))
            parameter->tell (static_cast<float> (shown_[index].normalized));
    for (std::uint32_t index = 0; index < sent && index < midiOut_.size(); ++index)
        addMessage (midi, midiOut_[index]);
}

bool PluginProcessor::isOutRoom (const juce::MidiBuffer& buffer) const noexcept
{
    const auto* storage = buffer.data.begin();
    return storage != nullptr
           && std::find (outRoomStorage_.begin(), outRoomStorage_.end(), storage) != outRoomStorage_.end();
}

// JUCE's VST3 wrapper reads the host's controllers from VST3's queues, one
// queue after another, and adds them before the host's events, so at one
// frame they come in the queues' order, which VST3 leaves to the host. This
// gives them the order that the Rust exporter gives VST3's queues:
//
//  - a queue's first point at a frame goes before any queue's second, so a
//    parameter number set and then closed with the null number keeps that
//    order
//  - among points of one place, a parameter number's address (98 to 101)
//    goes first, then a high byte (0 to 31), then the rest
//  - every other message at the frame goes after the controllers
//
// A queue's points at one frame are next to each other, since the wrapper
// adds each queue's points in turn. The packets' own order breaks ties, and
// std::sort works in place, so this allocates nothing.
void PluginProcessor::rankControllers (std::uint32_t count) noexcept
{
    const auto packets = juce::jmin (static_cast<std::size_t> (count), ranked_.size());
    // The frame and queue of the packet before. A queue is a channel's
    // controller, its channel pressure or its bend, and 0 is none, since a
    // queue's status is 0xB0 or more.
    std::uint32_t lastFrame = 0;
    std::uint32_t lastQueue = 0;
    std::uint32_t place = 0;
    for (std::size_t index = 0; index < packets; ++index)
    {
        const auto& packet = midiIn_[index];
        const auto head = packet.words[0];
        const auto status = (head >> 16) & 0xFFu;
        const auto controller = (head >> 8) & 0x7Fu;
        const auto kind = status & 0xF0u;
        const bool queued = (head >> 28) == 0x2u && (kind == 0xB0u || kind == 0xD0u || kind == 0xE0u);
        const auto queue = queued ? (status << 8 | (kind == 0xB0u ? controller : 0u)) : 0u;
        if (queue != 0 && packet.frame == lastFrame && queue == lastQueue)
            ++place;
        else
            place = 0;
        lastFrame = packet.frame;
        lastQueue = queue;
        std::uint64_t role = 2;
        if (kind == 0xB0u && controller >= 98 && controller <= 101)
            role = 0;
        else if (kind == 0xB0u && controller <= 31)
            role = 1;
        // The key packs, from the top, the frame in 32 bits, one bit for a
        // packet that no queue holds, the place in 13, the role in 2 and the
        // packet's index in 16. The index fits its bits only while the room
        // has at most 65,536 packets.
        static_assert (midiRoom <= 0x10000, "a packet's index outgrows its 16 bits of the key");
        const std::uint64_t key = static_cast<std::uint64_t> (packet.frame) << 32
                                  | static_cast<std::uint64_t> (queued ? 0u : 1u) << 31
                                  | static_cast<std::uint64_t> (juce::jmin (place, 0x1FFFu)) << 18
                                  | role << 16
                                  | static_cast<std::uint64_t> (index);
        ranked_[index] = Ranked { key, packet };
    }
    std::sort (ranked_.begin(), ranked_.begin() + static_cast<std::ptrdiff_t> (packets),
               [] (const Ranked& a, const Ranked& b) { return a.key < b.key; });
    for (std::size_t index = 0; index < packets; ++index)
        midiIn_[index] = ranked_[index].packet;
}

void PluginProcessor::addMessage (juce::MidiBuffer& midi, const HaptoPacket& packet)
{
    const auto head = packet.words[0];
    const auto frame = static_cast<int> (packet.frame);
    const auto type = head >> 28;
    const auto group = static_cast<int> ((head >> 24) & 0xF);
    const auto status = static_cast<juce::uint8> ((head >> 16) & 0xFF);
    // Any message on a SysEx's group but real time ends it, as the UMP
    // specification says: it is dropped, and the rest of it passes unread.
    if (type != 0x3 && group == sysexGroup_ && ! (type == 0x1 && status >= 0xF8))
    {
        sysexOut_.clear();
        sysexGroup_ = -1;
        sysexSkipping_ = static_cast<std::uint16_t> (sysexSkipping_ | 1u << group);
    }
    const std::array<juce::uint8, 3> bytes { status, static_cast<juce::uint8> ((head >> 8) & 0x7F),
                                             static_cast<juce::uint8> (head & 0x7F) };
    switch (type)
    {
        case 0x1:
        case 0x2:
            // The downgrade sends only what MIDI 1.0 has a message for, each
            // as long as its status says.
            if (const auto length = messageLength (status); length > 0)
                midi.addEvent (bytes.data(), length, frame);
            return;
        case 0x3:
            addSysEx (midi, packet);
            return;
        default:
            // A MIDI 2.0 or utility packet, which a MidiBuffer cannot hold; the
            // plugin was asked for MIDI 1.0.
            return;
    }
}

// One 7-bit SysEx packet, joined with the ones before it by the rules the
// Rust side's SysExJoin follows: one SysEx at a time, another group's begun
// while one is under way dropped, and a part whose start never came dropped.
// The room was reserved, so joining allocates nothing, and a SysEx past it is
// dropped.
void PluginProcessor::addSysEx (juce::MidiBuffer& midi, const HaptoPacket& packet)
{
    const auto head = packet.words[0];
    const auto group = static_cast<int> ((head >> 24) & 0xF);
    const auto bit = static_cast<std::uint16_t> (1u << group);
    const auto form = (head >> 20) & 0xF;
    // The downgrade sends no packet of a reserved status.
    if (form > 3)
        return;
    const bool begins = form == 0 || form == 1;
    const bool ends = form == 0 || form == 3;
    if (begins)
        sysexSkipping_ = static_cast<std::uint16_t> (sysexSkipping_ & ~bit);
    else if ((sysexSkipping_ & bit) != 0)
    {
        if (ends)
            sysexSkipping_ = static_cast<std::uint16_t> (sysexSkipping_ & ~bit);
        return;
    }
    if (sysexGroup_ >= 0 && sysexGroup_ != group)
    {
        if (begins && ! ends)
            sysexSkipping_ = static_cast<std::uint16_t> (sysexSkipping_ | bit);
        return;
    }
    if (begins)
    {
        sysexOut_.clear();
        sysexOut_.push_back (0xF0);
        sysexGroup_ = group;
        sysexOverflow_ = false;
    }
    if (sysexGroup_ != group)
        return;
    const auto count = juce::jmin (6u, (head >> 16) & 0xF);
    const auto second = packet.words[1];
    const std::array<juce::uint8, 6> data { static_cast<juce::uint8> ((head >> 8) & 0x7F),
                                            static_cast<juce::uint8> (head & 0x7F),
                                            static_cast<juce::uint8> ((second >> 24) & 0x7F),
                                            static_cast<juce::uint8> ((second >> 16) & 0x7F),
                                            static_cast<juce::uint8> ((second >> 8) & 0x7F),
                                            static_cast<juce::uint8> (second & 0x7F) };
    if (sysexOut_.size() + count + 1 > sysexRoom)
        sysexOverflow_ = true;
    if (! sysexOverflow_)
        sysexOut_.insert (sysexOut_.end(), data.begin(), data.begin() + count);
    if (! ends)
        return;
    if (! sysexOverflow_)
    {
        sysexOut_.push_back (0xF7);
        midi.addEvent (sysexOut_.data(), static_cast<int> (sysexOut_.size()), static_cast<int> (packet.frame));
    }
    sysexOut_.clear();
    sysexGroup_ = -1;
}

void PluginProcessor::processBlockBypassed (juce::AudioBuffer<float>& buffer, juce::MidiBuffer&)
{
    // A bypass that starts asks the plugin's reset, which its first block
    // after the bypass runs, so a voice whose note-off the bypass kept from
    // it does not sound on.
    const bool starts = ! std::exchange (bypassing_, true);
    if (starts && instance_ != nullptr)
        plugin_.reset (instance_);

    // As JUCE's own does, outputs with no input start silent.
    const auto inputs = juce::jmin (getMainBusNumInputChannels(), buffer.getNumChannels());
    for (auto channel = inputs; channel < buffer.getNumChannels(); ++channel)
        buffer.clear (channel, 0, buffer.getNumSamples());

    // JUCE's own then passes the input through undelayed, which a host that
    // compensates for the latency would play that much early.
    const auto latency = juce::jmin (bypassLatency_.load (std::memory_order_relaxed),
                                     bypassDelay_.getNumSamples());
    if (latency <= 0)
        return;
    // A bypass that starts begins from silence, not from what the last one
    // left in the line; clearing the line allocates nothing.
    if (starts)
    {
        bypassDelay_.clear();
        bypassPosition_ = 0;
    }
    if (bypassPosition_ >= latency)
        bypassPosition_ = 0;

    auto position = bypassPosition_;
    for (auto channel = 0; channel < juce::jmin (inputs, bypassDelay_.getNumChannels()); ++channel)
    {
        auto* samples = buffer.getWritePointer (channel);
        auto* line = bypassDelay_.getWritePointer (channel);
        position = bypassPosition_;
        for (auto index = 0; index < buffer.getNumSamples(); ++index)
        {
            const auto input = samples[index];
            samples[index] = line[position];
            line[position] = input;
            if (++position == latency)
                position = 0;
        }
    }
    bypassPosition_ = position;
}

double PluginProcessor::getTailLengthSeconds() const
{
    if (instance_ == nullptr)
        return 0.0;

    const auto tail = plugin_.tail (instance_);
    if (tail == HAPTO_TAIL_INFINITE)
        return std::numeric_limits<double>::infinity();

    // The rate JUCE's wrapper set at initialisation or setup, as it reads it
    // back to turn these seconds into frames, so a host may ask before the
    // first activation.
    const auto sampleRate = getSampleRate();
    return (tail == HAPTO_TAIL_NONE || sampleRate <= 0.0) ? 0.0 : tail / sampleRate;
}

void PluginProcessor::getStateInformation (juce::MemoryBlock& destination)
{
    if (instance_ != nullptr)
        plugin_.save (instance_, &destination, &writeBlock);
}

void PluginProcessor::setStateInformation (const void* data, int sizeInBytes)
{
    // A block that is not the plugin's changes nothing.
    if (instance_ == nullptr || data == nullptr || sizeInBytes <= 0)
        return;

    if (plugin_.load (instance_, static_cast<const std::uint8_t*> (data), static_cast<std::size_t> (sizeInBytes)))
        for (auto* parameter : parameters_)
            parameter->forgetTold();
}

juce::AudioProcessorParameter* PluginProcessor::getBypassParameter() const
{
    return bypass_;
}

void PluginProcessor::timerCallback()
{
    plugin_.idle (instance_);
}

void PluginProcessor::reportLatency()
{
    const auto latency = static_cast<int> (plugin_.latency (instance_));
    setLatencySamples (latency);
    bypassLatency_.store (latency, std::memory_order_relaxed);
}

PluginProcessor::Parameter* PluginProcessor::parameterAt (std::uint32_t index) const noexcept
{
    return index < parameters_.size() ? parameters_[index] : nullptr;
}

void PluginProcessor::onBeginEdit (void* context, std::uint32_t index) noexcept
{
    if (auto* parameter = static_cast<PluginProcessor*> (context)->parameterAt (index))
        parameter->beginChangeGesture();
}

void PluginProcessor::onPerformEdit (void* context, std::uint32_t index, double normalized) noexcept
{
    // The plugin already stored the value, so this notifies rather than
    // writes, which setValueNotifyingHost would. JUCE's VST3 wrapper sets its
    // own copy and, while the transport is stopped, writes it back through
    // setValue, which stores what the store holds unless a host write
    // landed since.
    if (auto* parameter = static_cast<PluginProcessor*> (context)->parameterAt (index))
        parameter->tell (static_cast<float> (normalized));
}

void PluginProcessor::onShowValue (void* context, std::uint32_t index, double normalized) noexcept
{
    // JUCE's AAX wrapper sends any notification on as a touch, a value and a
    // release, which is a user's edit to Pro Tools. So Pro Tools gets none and
    // shows the value that it last had.
    auto& self = *static_cast<PluginProcessor*> (context);
    if (self.wrapperType == wrapperType_AAX)
        return;

    // A notification with no gesture around it. JUCE's Audio Units wrapper
    // sends it on as a value event, which Logic Pro shows and doesn't record.
    if (auto* parameter = self.parameterAt (index))
        parameter->tell (static_cast<float> (normalized));
}

void PluginProcessor::onEndEdit (void* context, std::uint32_t index) noexcept
{
    if (auto* parameter = static_cast<PluginProcessor*> (context)->parameterAt (index))
        parameter->endChangeGesture();
}

void PluginProcessor::onRestart (void* context, std::uint32_t flags) noexcept
{
    auto& self = *static_cast<PluginProcessor*> (context);
    if ((flags & HAPTO_RESTART_LATENCY) != 0)
        self.reportLatency();

    // JUCE offers no "re-read every value" for a plugin with one program:
    // each parameter that moved tells the host instead, which JUCE's
    // wrappers send on as an edit outside any gesture. Cubase records those
    // in every automation mode, and other hosts may. A stale value in the host
    // would be worse, and it is rare, because only a preset, a sync from
    // outside the audio thread or, through JUCE's VST3 wrapper, a value that
    // no block has shown leads to it.
    if ((flags & HAPTO_RESTART_VALUES) != 0)
        for (auto* parameter : self.parameters_)
            parameter->tellIfMoved();

    // State no parameter holds changed. JUCE's wrappers pass it on in the
    // format's own way, where it has one, so the host offers to save.
    if ((flags & HAPTO_RESTART_STATE) != 0)
        self.updateHostDisplay (ChangeDetails().withNonParameterStateChanged (true));
}

} // namespace hapto

//==============================================================================
juce::AudioProcessor* JUCE_CALLTYPE createPluginFilter()
{
    return new hapto::PluginProcessor();
}
