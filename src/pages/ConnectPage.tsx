import { useEffect, useMemo, useState } from 'react';
import { Eye, EyeOff, Send } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { CopyButton } from '@/components/CopyButton';
import { Button } from '@/components/ui/Button';
import { Badge, Card, CardDescription, CardTitle } from '@/components/ui/Card';
import { Field } from '@/components/ui/Field';
import { Textarea } from '@/components/ui/Input';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Notice } from '@/components/ui/Notice';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/Tabs';
import { t } from '@/i18n/zh';
import { api } from '@/lib/api';
import { describeAttemptSummary, formatDuration, maskKey } from '@/lib/format';
import { baseUrlWithV1, buildGuides } from '@/lib/guides';
import type { OutletTestResult } from '@/lib/types';
import type { Vendor } from '@/lib/types';
import {
  errorMessage,
  useConnectInfoQuery,
  useVendorsQuery,
} from '@/state/queries';

const EMPTY_VENDORS: Vendor[] = [];

export function ConnectPage() {
  const infoQuery = useConnectInfoQuery();
  const vendorsQuery = useVendorsQuery();
  const info = infoQuery.data;
  const vendors = vendorsQuery.data ?? EMPTY_VENDORS;

  const [showKey, setShowKey] = useState(false);
  const [testModel, setTestModel] = useState('');
  const [prompt, setPrompt] = useState('你好，请回复 OK');
  const [sending, setSending] = useState(false);
  const [result, setResult] = useState<OutletTestResult | null>(null);
  const [testError, setTestError] = useState<string | null>(null);

  useEffect(() => {
    if (!info) return;
    if (!info.models.includes(testModel)) {
      setTestModel(info.models[0] ?? '');
    }
  }, [info, testModel]);

  const vendorName = useMemo(() => {
    const map = new Map(vendors.map((vendor) => [vendor.id, vendor.name]));
    return (id: string) => map.get(id) ?? id;
  }, [vendors]);

  const guides = useMemo(() => {
    if (!info) return [];
    return buildGuides({
      baseUrl: info.base_url,
      accessKey: info.access_key,
      requireAccessKey: info.require_access_key,
      models: info.models,
    });
  }, [info]);

  if (infoQuery.isLoading) {
    return <p className="text-sm text-label-2">{t('common.loading')}</p>;
  }
  if (!info) {
    return (
      <Notice tone="danger" role="alert">
        {infoQuery.error ? errorMessage(infoQuery.error) : t('common.error')}
      </Notice>
    );
  }

  const baseV1 = baseUrlWithV1(info.base_url);

  const sendTest = async () => {
    if (!testModel) {
      setTestError(t('connect.testNoModels'));
      return;
    }
    setSending(true);
    setTestError(null);
    setResult(null);
    try {
      const outcome = await api.sendOutletTest(testModel, prompt);
      setResult(outcome);
    } catch (err) {
      setTestError(errorMessage(err));
    } finally {
      setSending(false);
    }
  };

  return (
    <div>
      <PageHeader subtitle={t('connect.subtitle')} />

      <div className="space-y-5">
        <Card className="p-0">
          <dl className="divide-y divide-separator">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3">
              <dt className="w-44 shrink-0 text-xs text-label-2">{t('connect.addrNoV1')}</dt>
              <dd
                className="min-w-0 flex-1 select-text break-all rounded-[6px] bg-fill px-2.5 py-1.5 font-mono text-xs leading-relaxed text-label"
                data-testid="addr-no-v1"
              >
                {info.base_url}
              </dd>
              <CopyButton
                text={info.base_url}
                label={t('connect.copyAddrNoV1')}
                size="icon"
                className="size-8"
              />
            </div>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3">
              <dt className="w-44 shrink-0 text-xs text-label-2">{t('connect.addrV1')}</dt>
              <dd
                className="min-w-0 flex-1 select-text break-all rounded-[6px] bg-fill px-2.5 py-1.5 font-mono text-xs leading-relaxed text-label"
                data-testid="addr-v1"
              >
                {baseV1}
              </dd>
              <CopyButton
                text={baseV1}
                label={t('connect.copyAddrV1')}
                size="icon"
                className="size-8"
              />
            </div>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3">
              <dt className="w-44 shrink-0 text-xs text-label-2">{t('connect.accessKey')}</dt>
              <dd
                className="min-w-0 flex-1 select-text break-all rounded-[6px] bg-fill px-2.5 py-1.5 font-mono text-xs leading-relaxed text-label"
                data-testid="access-key-value"
              >
                {showKey ? info.access_key : maskKey(info.access_key)}
              </dd>
              <div className="flex items-center gap-1">
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label={showKey ? t('connect.hideKey') : t('connect.showKey')}
                  onClick={() => setShowKey((value) => !value)}
                >
                  {showKey ? <EyeOff aria-hidden /> : <Eye aria-hidden />}
                  {showKey ? t('connect.hideKey') : t('connect.showKey')}
                </Button>
                <CopyButton
                  text={info.access_key}
                  label={t('connect.copyKey')}
                  size="icon"
                  className="size-8"
                />
              </div>
            </div>
          </dl>
          {!info.require_access_key ? (
            <div className="px-4 pb-4">
              <Notice tone="warning" data-testid="key-check-off">
                <span className="font-semibold">{t('connect.keyCheckOff')}：</span>
                {t('connect.keyCheckOffHint')}
              </Notice>
            </div>
          ) : null}
        </Card>

        <Card>
          <CardTitle>{t('connect.models')}</CardTitle>
          {info.models.length === 0 ? (
            <p className="mt-2 text-sm text-label-2">{t('connect.modelsEmpty')}</p>
          ) : (
            <ul className="mt-3 flex flex-wrap gap-1.5" aria-label={t('connect.models')}>
              {info.models.map((model) => (
                <li
                  key={model}
                  className="flex items-center gap-0.5 rounded-full border border-separator bg-fill py-0.5 pl-2.5 pr-1"
                >
                  <span className="select-text font-mono text-xs text-label">{model}</span>
                  <CopyButton
                    text={model}
                    label={t('connect.copyModel', { name: model })}
                    size="icon"
                    className="size-7"
                  />
                </li>
              ))}
            </ul>
          )}
        </Card>

        <Card>
          <CardTitle>{t('connect.guides')}</CardTitle>
          <Tabs defaultValue={guides[0]?.id ?? 'codex'} className="mt-3">
            <TabsList className="flex-wrap">
              {guides.map((guide) => (
                <TabsTrigger key={guide.id} value={guide.id}>
                  {guide.title}
                </TabsTrigger>
              ))}
            </TabsList>
            {guides.map((guide) => (
              <TabsContent key={guide.id} value={guide.id} className="pt-3">
                <div data-testid={`guide-${guide.id}`} className="select-text">
                  <h3 className="text-sm font-semibold text-label">{guide.title}</h3>
                  <dl className="mt-2.5 grid grid-cols-1 gap-x-4 gap-y-2 rounded-[10px] border border-separator bg-fill p-3 text-xs sm:grid-cols-[110px_1fr]">
                    <dt className="text-label-2">{t('connect.protocolLabel')}</dt>
                    <dd className="font-medium text-label">{guide.protocol}</dd>
                    <dt className="text-label-2">{t('connect.addressLabel')}</dt>
                    <dd className="flex flex-wrap items-center gap-1.5">
                      <span className="break-all font-mono text-label">{guide.address}</span>
                      <CopyButton
                        text={guide.address}
                        label={`复制 ${guide.title} 地址`}
                        size="icon"
                        className="size-7"
                      />
                    </dd>
                    <dt className="text-label-2">{t('connect.keyLabel')}</dt>
                    <dd className="break-all text-label">{guide.keyHint}</dd>
                    <dt className="text-label-2">{t('connect.modelLabel')}</dt>
                    <dd className="break-all font-mono text-label">{guide.modelHint}</dd>
                  </dl>
                  <ol className="mt-3.5 space-y-3">
                    {guide.steps.map((step, index) => (
                      <li key={index} className="flex gap-2.5 text-xs">
                        <span className="flex size-5 shrink-0 items-center justify-center rounded-full bg-fill text-xs font-medium tabular-nums text-label-2">
                          {index + 1}
                        </span>
                        <div className="min-w-0 flex-1">
                          <p className="font-medium text-label">{step.title}</p>
                          {step.detail ? (
                            <p className="mt-0.5 leading-relaxed text-label-2">{step.detail}</p>
                          ) : null}
                          {step.code ? (
                            <pre className="mt-1.5 overflow-x-auto rounded-[8px] border border-separator bg-fill px-3 py-2 font-mono text-xs leading-relaxed text-label">
                              {step.code}
                            </pre>
                          ) : null}
                        </div>
                      </li>
                    ))}
                  </ol>
                  {guide.note ? (
                    <Notice tone="info" className="mt-3">
                      {guide.note}
                    </Notice>
                  ) : null}
                </div>
              </TabsContent>
            ))}
          </Tabs>
        </Card>

        <Card>
          <CardTitle>{t('connect.testTitle')}</CardTitle>
          <CardDescription>{t('connect.testDesc')}</CardDescription>
          <div className="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-[220px_1fr]">
            <Field htmlFor="outlet-test-model" label={t('connect.testModel')}>
              <NativeSelect
                id="outlet-test-model"
                value={testModel}
                disabled={info.models.length === 0}
                onChange={(event) => setTestModel(event.target.value)}
              >
                {info.models.length === 0 ? <option value="">{t('common.none')}</option> : null}
                {info.models.map((model) => (
                  <option key={model} value={model}>
                    {model}
                  </option>
                ))}
              </NativeSelect>
            </Field>
            <Field htmlFor="outlet-test-prompt" label={t('connect.testPrompt')}>
              <Textarea
                id="outlet-test-prompt"
                className="min-h-8 py-1.5 font-sans"
                rows={1}
                value={prompt}
                onChange={(event) => setPrompt(event.target.value)}
              />
            </Field>
          </div>
          <div className="mt-3">
            <Button
              variant="primary"
              loading={sending}
              disabled={info.models.length === 0}
              onClick={() => void sendTest()}
            >
              <Send aria-hidden />
              {sending ? t('connect.testing') : t('connect.sendTest')}
            </Button>
          </div>

          {testError ? (
            <Notice tone="danger" role="alert" className="mt-3 select-text">
              {testError}
            </Notice>
          ) : null}

          {result ? (
            <div
              data-testid="outlet-test-result"
              className="mt-3 select-text space-y-2.5 rounded-[10px] border border-separator bg-fill p-3.5 text-xs"
            >
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone={result.ok ? 'success' : 'danger'} dot>
                  {result.ok ? t('connect.testOk') : t('connect.testFail')}
                </Badge>
                <span className="text-label-2">
                  {t('connect.testElapsed')} {formatDuration(result.elapsed_ms)}
                </span>
                <span className="text-label-2">
                  {t('connect.testStatus')} {result.status}
                </span>
              </div>
              <dl className="grid grid-cols-1 gap-x-3 gap-y-1.5 sm:grid-cols-[120px_1fr]">
                <dt className="text-label-2">{t('connect.testUpstream')}</dt>
                <dd className="break-all text-label">
                  {result.upstream
                    ? `${vendorName(result.upstream.split('/')[0] ?? '')}（${result.upstream}）`
                    : '—'}
                </dd>
                {result.attempts.length > 0 ? (
                  <>
                    <dt className="text-label-2">{t('connect.testAttempts')}</dt>
                    <dd className="flex flex-wrap items-center gap-1.5">
                      {result.attempts.map((item, index) => (
                        <span key={index} className="flex items-center gap-1.5">
                          {index > 0 ? (
                            <span className="text-label-3" aria-hidden>
                              →
                            </span>
                          ) : null}
                          <Badge tone="neutral">{describeAttemptSummary(item, vendorName)}</Badge>
                        </span>
                      ))}
                    </dd>
                  </>
                ) : null}
                {result.reply ? (
                  <>
                    <dt className="text-label-2">{t('connect.testReply')}</dt>
                    <dd className="whitespace-pre-wrap break-words text-label">{result.reply}</dd>
                  </>
                ) : null}
                {result.error ? (
                  <>
                    <dt className="text-label-2">{t('connect.testError')}</dt>
                    <dd className="break-words text-danger">{result.error}</dd>
                  </>
                ) : null}
              </dl>
            </div>
          ) : null}
        </Card>
      </div>
    </div>
  );
}
