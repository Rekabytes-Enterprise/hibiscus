import { randomUUID } from 'expo-crypto';
import * as SecureStore from 'expo-secure-store';
import { useEffect, useRef, useState } from 'react';
import {
  ActivityIndicator, AppState, FlatList, Image, Modal, Pressable, ScrollView, StyleSheet, Text, TextInput, View,
} from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';
import { CompanionError, isCommand, loadChat, pair, submit, type Action, type Chat, type Command } from '../companion';

const storageKey = 'hibiscus.companion';
const palette = { background: '#171517', surface: '#242024', line: '#3e333d', muted: '#beb0ba', text: '#f7edf3', pink: '#f5a4c7', raspberry: '#8f325d', green: '#b7e1b6', red: '#f2a0a4' };
const message = (error: unknown) => error instanceof Error ? error.message : String(error);

type Connection = { token: string; pending: Command | null };
type LinkState = { kind: 'connecting' } | { kind: 'online'; chat: Chat } | { kind: 'offline'; message: string };

async function restore(): Promise<Connection | null> {
  const raw = await SecureStore.getItemAsync(storageKey);
  if (!raw) return null;
  const value: unknown = JSON.parse(raw);
  if (typeof value !== 'object' || value === null || !('token' in value) || !('pending' in value)
    || typeof value.token !== 'string' || !/^[a-f0-9]{64}$/.test(value.token)
    || (value.pending !== null && !isCommand(value.pending))) {
    await SecureStore.deleteItemAsync(storageKey);
    return null;
  }
  return { token: value.token, pending: value.pending };
}

async function save(connection: Connection | null) {
  if (connection) await SecureStore.setItemAsync(storageKey, JSON.stringify(connection));
  else await SecureStore.deleteItemAsync(storageKey);
}

function Button({ label, onPress, disabled = false, primary = false }: {
  label: string; onPress: () => void; disabled?: boolean; primary?: boolean;
}) {
  return <Pressable accessibilityRole="button" disabled={disabled} onPress={onPress} style={({ pressed }) => [
    styles.button, primary && styles.primary, (disabled || pressed) && styles.dim,
  ]}>
    <Text style={[styles.buttonLabel, primary && styles.primaryLabel]}>{label}</Text>
  </Pressable>;
}

export default function Companion() {
  const [connection, setConnection] = useState<Connection | null>(null);
  const connectionRef = useRef<Connection | null>(null);
  const [loading, setLoading] = useState(true);
  const [working, setWorking] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [code, setCode] = useState('');
  const [draft, setDraft] = useState('');
  const [steer, setSteer] = useState(false);
  const [problem, setProblem] = useState('');
  const [link, setLink] = useState<LinkState>({ kind: 'connecting' });
  const [active, setActive] = useState(AppState.currentState === 'active' || AppState.currentState === null);
  const [retry, setRetry] = useState(false);
  const [showDiff, setShowDiff] = useState(false);
  const list = useRef<FlatList<Chat['items'][number]>>(null);
  const atBottom = useRef(true);
  const sending = useRef(false);

  function apply(next: Connection | null) {
    connectionRef.current = next;
    setConnection(next);
  }

  useEffect(() => {
    let live = true;
    void restore().then(
      (data) => { if (live) apply(data); },
      (error) => { if (live) setProblem(message(error)); },
    ).finally(() => { if (live) setLoading(false); });
    const listener = AppState.addEventListener('change', (state) => setActive(state === 'active'));
    return () => { live = false; listener.remove(); };
  }, []);

  const token = connection?.token;
  const pending = connection?.pending;
  useEffect(() => {
    if (!token || !active) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    async function poll(auth: string) {
      try {
        const { chat, receipt } = await loadChat(auth, pending?.id);
        if (!live || connectionRef.current?.token !== auth) return;
        setLink({ kind: 'online', chat });
        if (pending && connectionRef.current.pending?.id === pending.id) {
          if (receipt?.status === 'accepted' || receipt?.status === 'rejected') {
            const next: Connection = { token: auth, pending: null };
            await save(next);
            if (connectionRef.current?.pending?.id !== pending.id) return;
            if (receipt.status === 'rejected') {
              setProblem(receipt.message);
              if (pending.action.kind === 'prompt') setDraft(pending.action.text);
            }
            apply(next);
            setRetry(false);
          } else {
            setRetry(receipt === null && !sending.current);
          }
        }
      } catch (error) {
        if (!live || connectionRef.current?.token !== auth) return;
        if (error instanceof CompanionError && error.status === 401) {
          if (pending?.action.kind === 'prompt') {
            setDraft(pending.action.text);
            setProblem('Sharing ended. Check the desktop chat before resending your message.');
          } else setProblem(error.message);
          await save(null).catch((error) => setProblem(message(error)));
          apply(null);
          setShowDiff(false);
          return;
        }
        setLink({ kind: 'offline', message: message(error) });
      } finally {
        if (live) timer = setTimeout(() => void poll(auth), 800);
      }
    }
    void poll(token);
    return () => { live = false; clearTimeout(timer); };
  }, [token, pending, active]);

  async function connect() {
    setWorking(true);
    setProblem('');
    try {
      const credential = await pair(code.replace(/[\s-]/g, '').toLowerCase());
      const next = { token: credential, pending: null };
      await save(next);
      setLink({ kind: 'connecting' });
      apply(next);
      setCode('');
    } catch (error) {
      setProblem(message(error));
    } finally {
      setWorking(false);
    }
  }

  async function disconnect() {
    setWorking(true);
    try {
      await save(null);
      if (pending?.action.kind === 'prompt') setDraft(pending.action.text);
      apply(null);
      setShowDiff(false);
      setProblem(pending ? 'Check the desktop chat before resending your message.' : '');
    } catch (error) {
      setProblem(message(error));
    } finally {
      setWorking(false);
    }
  }

  async function send(action?: Action) {
    const current = connectionRef.current;
    if (!current || sending.current || link.kind !== 'online') return;
    const command = current.pending ?? (action && { id: randomUUID().replaceAll('-', ''), action });
    if (!command || (current.pending && action)) return;
    sending.current = true;
    setSubmitting(true);
    setRetry(false);
    setProblem('');
    try {
      if (!current.pending) {
        const next = { token: current.token, pending: command };
        await save(next);
        apply(next);
        if (command.action.kind === 'prompt') {
          setDraft('');
          setSteer(false);
        }
      }
      await submit(current.token, command);
    } catch (error) {
      if (connectionRef.current?.pending?.id !== command.id) {
        if (connectionRef.current?.token === current.token && !current.pending && !connectionRef.current.pending) setProblem(message(error));
        return;
      }
      if (error instanceof CompanionError && [400, 409].includes(error.status)) {
        const next = { token: current.token, pending: null };
        try {
          await save(next);
          if (command.action.kind === 'prompt') setDraft(command.action.text);
          apply(next);
        } catch (storageError) {
          setProblem(message(storageError));
          return;
        }
      }
      setProblem(message(error));
    } finally {
      sending.current = false;
      setSubmitting(false);
    }
  }

  if (loading) return <SafeAreaView style={styles.center}><ActivityIndicator color={palette.pink} /></SafeAreaView>;
  if (!connection) return <SafeAreaView style={styles.screen}>
    <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={styles.pairScreen}>
      <Image source={require('../../assets/hibiscus.png')} style={styles.logo} accessibilityIgnoresInvertColors />
      <Text accessibilityRole="header" style={styles.hero}>Connect to Hibiscus</Text>
      <Text style={styles.body}>Connect your Android device over USB. On your computer, open a chat and choose Share chat with Hibiscus Android.</Text>
      <Text style={styles.label}>Pairing code</Text>
      <TextInput accessibilityLabel="Pairing code" value={code} onChangeText={setCode} autoCapitalize="none" autoCorrect={false}
        placeholder="Enter the code from desktop" placeholderTextColor={palette.muted} style={styles.input} maxLength={24}
        returnKeyType="go" onSubmitEditing={() => { if (!working && /^[\da-f]{16}$/.test(code.replace(/[\s-]/g, '').toLowerCase())) void connect(); }} />
      {problem ? <Text accessibilityRole="alert" style={styles.error}>{problem}</Text> : null}
      <Button primary label={working ? 'Connecting…' : 'Pair device'} disabled={working || !/^[\da-f]{16}$/.test(code.replace(/[\s-]/g, '').toLowerCase())} onPress={() => void connect()} />
    </ScrollView>
  </SafeAreaView>;

  const chat = link.kind === 'online' ? link.chat : undefined;
  const running = chat?.running ?? false;
  const isSteering = running && steer;

  return <SafeAreaView style={styles.screen}>
    <View style={styles.header}>
      <View style={styles.inline}>
        <Text accessibilityRole="header" style={[styles.title, styles.grow]} numberOfLines={1}>{chat?.title ?? 'Hibiscus'}</Text>
        <Button label="Disconnect" disabled={working || submitting} onPress={() => void disconnect()} />
      </View>
      {chat ? <>
        <Text style={styles.label} numberOfLines={2}>{chat.workspace}{chat.model ? `  ·  ${chat.model.id}` : ''}</Text>
        <Text style={[styles.label, chat.codex === true && styles.connected]}>
          {chat.codex === true ? 'Codex · Connected on desktop' : chat.codex === false ? 'Codex · Sign in on desktop' : 'Codex · Status unavailable'}
        </Text>
        <View style={styles.inline}>
          <Text accessibilityLiveRegion="polite" style={[styles.label, styles.grow]}>
            {running ? 'Hibi is working' : 'Ready'}{chat.queued ? ` · ${chat.queued} queued` : ''}
          </Text>
          <Button label="Changes" onPress={() => setShowDiff(true)} />
        </View>
      </> : <Text accessibilityLiveRegion="polite" style={styles.label}>{link.kind === 'offline' ? 'Desktop disconnected' : 'Connecting…'}</Text>}
    </View>
    {!chat && link.kind === 'offline' ? <View style={styles.offline}><Text style={styles.body}>{link.message}</Text></View> : null}
    <FlatList ref={list} data={chat?.items ?? []} keyExtractor={(_, i) => String(i)} style={styles.grow}
      contentContainerStyle={styles.transcript} keyboardShouldPersistTaps="handled"
      onScroll={(event) => {
        const { layoutMeasurement, contentOffset, contentSize } = event.nativeEvent;
        atBottom.current = layoutMeasurement.height + contentOffset.y >= contentSize.height - 80;
      }}
      onContentSizeChange={() => { if (atBottom.current && chat?.items.length) list.current?.scrollToEnd({ animated: false }); }}
      renderItem={({ item }) => {
        if (item.kind === 'tool') return <Text style={[styles.tool, item.error && styles.error]}>{item.running ? 'Running' : item.error ? 'Failed' : 'Completed'} · {item.name}</Text>;
        if (item.kind === 'notice') return <Text style={item.error ? styles.error : styles.label}>{item.text}</Text>;
        return <View style={[styles.bubble, item.kind === 'user' && styles.userBubble]}>
          <Text style={styles.speaker}>{item.kind === 'user' ? 'You' : 'Hibi'}</Text>
          <Text selectable style={styles.body}>{item.text}</Text>
        </View>;
      }} />
    <View style={styles.composer}>
      <TextInput accessibilityLabel="Message" value={draft} onChangeText={setDraft} editable={!pending} multiline maxLength={4000}
        placeholder={running ? 'Write a follow-up…' : 'Message Hibi…'} placeholderTextColor={palette.muted} style={[styles.input, styles.draft]} />
      {problem ? <Text accessibilityRole="alert" style={styles.error}>{problem}</Text> : null}
      {pending ? <Text accessibilityLiveRegion="polite" style={styles.label}>
        {retry ? 'Delivery is unconfirmed.' : 'Waiting for desktop to accept the action…'}
      </Text> : null}
      <View style={styles.inline}>
        {running ? <Button label="Stop" disabled={!!pending} onPress={() => void send({ kind: 'stop' })} /> : null}
        {running ? <Button label={isSteering ? 'Mode: Steer' : 'Mode: Queue'} disabled={!!pending} onPress={() => setSteer(!steer)} /> : null}
        <View style={styles.grow} />
        {retry && pending ? <Button label="Retry delivery" primary disabled={!chat || submitting} onPress={() => void send()} />
          : <Button label={isSteering ? 'Steer' : running ? 'Queue' : 'Send'} primary disabled={!chat || !!pending || submitting || !draft.trim()}
            onPress={() => void send({ kind: 'prompt', text: draft.trim(), mode: isSteering ? 'steer' : 'queue' })} />}
      </View>
    </View>
    <Modal visible={showDiff && !!chat} animationType="slide" onRequestClose={() => setShowDiff(false)}>
      <SafeAreaView style={styles.screen}>
        <View style={[styles.header, styles.inline]}><Text accessibilityRole="header" style={[styles.title, styles.grow]}>Changes</Text>
          <Button label="Done" onPress={() => setShowDiff(false)} /></View>
        <ScrollView contentContainerStyle={styles.transcript}>
          {chat?.diff?.truncated ? <Text style={styles.label}>Diff is shortened. Open the desktop for the full changes.</Text> : null}
          {chat?.diff ? <ScrollView horizontal><Text selectable style={styles.diff}>{chat.diff.text.split('\n').map((line, i) =>
            <Text key={i} style={line.startsWith('+') ? styles.connected : line.startsWith('-') ? styles.error : undefined}>{line}{'\n'}</Text>
          )}</Text></ScrollView> : <Text style={styles.body}>No workspace diff is available.</Text>}
        </ScrollView>
      </SafeAreaView>
    </Modal>
  </SafeAreaView>;
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: palette.background },
  center: { flex: 1, justifyContent: 'center', backgroundColor: palette.background },
  pairScreen: { flexGrow: 1, justifyContent: 'center', gap: 15, paddingHorizontal: 25, paddingVertical: 30, maxWidth: 500, width: '100%', alignSelf: 'center' },
  logo: { width: 64, height: 64, marginBottom: 4 },
  hero: { color: palette.text, fontSize: 31, fontWeight: '700' },
  title: { color: palette.text, fontSize: 21, fontWeight: '700' },
  body: { color: palette.text, fontSize: 15, lineHeight: 22 },
  label: { color: palette.muted, fontSize: 13, lineHeight: 19 },
  speaker: { color: palette.pink, fontSize: 13, fontWeight: '700' },
  error: { color: palette.red, fontSize: 14, lineHeight: 20 },
  connected: { color: palette.green },
  input: { color: palette.text, backgroundColor: palette.surface, borderColor: palette.line, borderWidth: 1, borderRadius: 11, padding: 12, fontSize: 16 },
  draft: { minHeight: 52, maxHeight: 145, textAlignVertical: 'top' },
  button: { borderWidth: 1, borderColor: palette.line, borderRadius: 9, minHeight: 44, paddingHorizontal: 12, justifyContent: 'center', alignItems: 'center' },
  primary: { backgroundColor: palette.raspberry, borderColor: palette.raspberry },
  buttonLabel: { color: palette.pink, fontSize: 13, fontWeight: '600' },
  primaryLabel: { color: '#fff' },
  dim: { opacity: 0.45 },
  grow: { flex: 1 },
  inline: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  header: { paddingHorizontal: 16, paddingVertical: 10, borderBottomWidth: 1, borderColor: palette.line, gap: 4 },
  offline: { padding: 16 },
  transcript: { padding: 16, gap: 12 },
  bubble: { alignSelf: 'flex-start', maxWidth: '100%', gap: 4 },
  userBubble: { backgroundColor: palette.surface, borderWidth: 1, borderColor: palette.line, padding: 11, borderRadius: 11, alignSelf: 'flex-end', maxWidth: '93%' },
  tool: { color: palette.muted, fontSize: 13, lineHeight: 20, paddingLeft: 10, borderLeftColor: palette.line, borderLeftWidth: 2 },
  composer: { paddingHorizontal: 16, paddingVertical: 10, borderTopWidth: 1, borderColor: palette.line, gap: 7 },
  diff: { color: palette.text, fontFamily: 'monospace', fontSize: 12, lineHeight: 18 },
});
